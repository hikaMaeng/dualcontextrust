import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (relative) => JSON.parse(readFileSync(new URL(relative, import.meta.url), "utf8"));

test("refined prompt examples shipped in the web image match experiment config patches", () => {
  const examples = read("../assets/refined-prompts.json");
  const patch = (factor) => read("../../scripts/experiments/improved_" + factor + ".json");
  assert.deepEqual(Object.keys(examples).sort(), ["evaluate", "writer"]);
  assert.equal(examples.evaluate, patch("e").plan.prompts.evaluate);
  assert.equal(examples.writer, patch("w").writers[0].prompt);
  for (const variable of ["items", "query", "context", "answer"]) {
    assert.ok(examples.evaluate.includes("{{" + variable + "}}"));
  }
  for (const variable of ["query", "pairs"]) {
    assert.ok(examples.writer.includes("{{" + variable + "}}"));
  }
});
