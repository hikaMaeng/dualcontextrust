import assert from "node:assert/strict";
import { test } from "node:test";
import { addPath, addVerifiedPath, editPath, parseDraft, pathNodes, publishable, validPath } from "../src/front/features/plan/graph/model.ts";

test("publication permits at most one context path, in request only", () => {
  const path = editPath(addPath({}), "path", "name", "Trial");
  const duplicate = editPath(addPath(path), "path-2", "name", "Another");
  assert.equal(publishable(path), true);
  assert.equal(publishable(duplicate), false);
  assert.equal(publishable({ release: path.request }), false);
  assert.equal(publishable({ ...path, researchItem: path.request }), false);
  assert.equal(publishable({ researchItem: guard }), true);
});

const guard = {
  entry: "path",
  maxSteps: 2,
  nodes: { path: {
    body: { implementation: "text-guard.v1", denyContains: ["excluded"] },
    onPass: { kind: "resume" }, onFail: { kind: "reject" }
  } }
};

test("adding a request path keeps every guard, destination and prior request step", () => {
  const seed = { request: structuredClone(guard), researchItem: structuredClone(guard), release: structuredClone(guard) };
  const initial = structuredClone(seed);
  const draft = addPath(seed);
  assert.deepEqual(seed, initial);
  assert.equal(draft.request.entry, "path-2");
  assert.equal(draft.request.maxSteps, 3);
  assert.deepEqual(draft.request.nodes.path, guard.nodes.path);
  assert.deepEqual(draft.request.nodes["path-2"].onPass, { kind: "node", id: "path" });
  assert.deepEqual(draft.request.nodes["path-2"].onFail, { kind: "reject" });
  assert.deepEqual(draft.researchItem, initial.researchItem);
  assert.deepEqual(draft.release, initial.release);
});

test("overrides respect placeholders, optional inheritance and nested branches", () => {
  let draft = addPath({});
  const [[id, node]] = pathNodes(draft);
  assert.equal(validPath(node.body), false);
  draft = editPath(draft, id, "name", "Experiment");
  draft = editPath(draft, id, "reasoningEffort", "none");
  assert.equal(draft.request.nodes[id].body.reasoningEffort, "none");
  draft = editPath(draft, id, "reasoningEffort", "");
  assert.equal("reasoningEffort" in draft.request.nodes[id].body, false);
  draft = editPath(draft, id, "evaluatePrompt", "{{query}} {{context}}");
  assert.equal(validPath(draft.request.nodes[id].body), false);
  draft = editPath(draft, id, "evaluatePrompt", "{{query}} {{context}} {{answer}}");
  assert.equal(validPath(draft.request.nodes[id].body), true);
  draft = editPath(draft, id, "planPrompt", "{{schema}} {{query}}");
  draft = editPath(draft, id, "selectPrompt", "{{schema}} {{query}}");
  assert.equal(validPath(draft.request.nodes[id].body), false);
  draft = editPath(draft, id, "selectPrompt", "{{schema}} {{input}}");
  assert.equal(validPath(draft.request.nodes[id].body), true);
  assert.deepEqual(parseDraft(JSON.stringify(draft)), draft);
});

test("reject malformed drafts before rendering path controls", () => {
  for (const text of ["{", "null", "[]", '{"request":{"nodes":null}}', '{"unknown":{}}',
    '{"request":{"entry":"x","maxSteps":1,"nodes":{"x":null}}}']) {
    assert.equal(parseDraft(text), null);
  }
});

test("path switches round trip explicit false, true and inherited values independently", () => {
  const base = editPath(editPath(addPath({}), "path", "name", "Trial"), "path", "mode", "reevaluate");
  for (const decompose of [false, true, ""]) {
    for (const procedure of [false, true, ""]) {
      const changed = editPath(editPath(base, "path", "decompose", decompose), "path", "procedure", procedure);
      const loaded = parseDraft(JSON.stringify(changed));
      assert.equal(publishable(loaded), true);
      const body = loaded.request.nodes.path.body;
      assert.equal(body.decompose, decompose === "" ? undefined : decompose);
      assert.equal(body.procedure, procedure === "" ? undefined : procedure);
      assert.equal(body.mode, "reevaluate");
      assert.deepEqual(editPath(editPath(loaded, "path", "procedure", ""), "path", "decompose", ""), base);
    }
  }
  assert.equal(publishable(editPath(base, "path", "decompose", "false")), false);
  assert.equal(publishable(editPath(base, "path", "procedure", "true")), false);
});

test("refined is opt-in, survives a graph round trip and can return to legacy behavior", () => {
  const base = editPath(addPath({}), "path", "name", "Refinement");
  assert.equal("refined" in base.request.nodes.path.body, false);
  for (const refined of [true, false]) {
    const saved = parseDraft(JSON.stringify(editPath(base, "path", "refined", refined)));
    assert.ok(publishable(saved));
    assert.equal(saved.request.nodes.path.body.refined, refined);
    assert.deepEqual(editPath(saved, "path", "refined", ""), base);
  }
  assert.equal(publishable(editPath(base, "path", "refined", "true")), false);
});

const testedPrompts = {
  writer: "{{query}} {{pairs}}",
  evaluate: "{{items}} {{query}} {{context}} {{answer}}"
};

test("verified presets preserve guards, routing and previous drafts, with review optional", () => {
  const source = { request: guard, researchItem: guard, release: guard };
  const snapshot = structuredClone(source);
  for (const mode of ["classic", "reevaluate"]) {
    const draft = addVerifiedPath(source, "W", mode, testedPrompts);
    assert.deepEqual(source, snapshot);
    assert.equal(draft.request.entry, "path-2");
    assert.equal(draft.request.maxSteps, guard.maxSteps + 1);
    assert.deepEqual(draft.request.nodes.path, guard.nodes.path);
    assert.deepEqual(draft.request.nodes["path-2"].onPass, { kind: "node", id: guard.entry });
    assert.equal(draft.researchItem, source.researchItem);
    assert.equal(draft.release, source.release);
    assert.deepEqual(draft.request.nodes["path-2"].body, {
      implementation: "context-path.v1", name: "W", mode, writer: "verified",
      writerPrompt: testedPrompts.writer, refined: true, decompose: false, procedure: false,
      ...(mode === "reevaluate" ? { evaluatePrompt: testedPrompts.evaluate } : {})
    });
    assert.ok(publishable(draft));
    const edited = editPath(draft, "path-2", "writerPrompt", testedPrompts.writer + " custom");
    assert.equal(addVerifiedPath(edited, "other", "classic", testedPrompts), edited);
    assert.equal(edited.request.nodes["path-2"].body.writerPrompt, testedPrompts.writer + " custom");
  }
});

test("inline writer and review prompts must match the selected writer", () => {
  const draft = addVerifiedPath({}, "W+E", "reevaluate", testedPrompts);
  const change = (key, value) => editPath(draft, "path", key, value);
  for (const text of ["", "{{pairs}}", "{{query}}", "한".repeat(12000) + testedPrompts.writer])
    assert.ok(!publishable(change("writerPrompt", text)));
  for (const text of ["", "{{query}} {{context}} {{answer}}", "{{items}} {{answer}}"])
    assert.ok(!publishable(change("evaluatePrompt", text)));
  for (const key of ["request", "active", "citations"]) {
    const other = change("writer", key);
    assert.ok(!publishable(other));
    assert.equal(other.request.nodes.path.body.writerPrompt, testedPrompts.writer);
    assert.ok(publishable(editPath(other, "path", "writerPrompt", "")));
  }
  assert.ok(!publishable(change("refined", false)));
  assert.ok(!publishable(change("writer", "other")));
  for (const mode of ["", "classic", "decompose"]) {
    assert.ok(publishable(editPath(change("mode", mode), "path", "evaluatePrompt", "")));
    assert.ok(!publishable(editPath(change("mode", mode), "path", "evaluatePrompt", "{{query}} {{context}} {{answer}}")));
  }
});
