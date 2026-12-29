import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as flush } from "node:timers/promises";
import { observe, share } from "../src/front/lib/changes.ts";

test("a progress change preserves unchanged run data", () => {
  const run = { plan: { items: [{ id: "A" }] }, nodes: ["A"], planProgress: { stage: "build" } };
  assert.equal(share(run, structuredClone(run)), run);
  const changed = structuredClone(run);
  changed.planProgress.stage = "answer";
  const next = share(run, changed);
  assert.equal(next.plan, run.plan);
  assert.equal(next.nodes, run.nodes);
  assert.equal(next.planProgress.stage, "answer");
  assert.equal(run.planProgress.stage, "build");
  assert.notEqual(share(run, { ...changed, nodes: [] }), run);
});

test("one stream, one follow-up per burst, visible consumers only", async t => {
  const streams = [];
  globalThis.window = globalThis;
  globalThis.location = { pathname: "/projects/default" };
  globalThis.document = new EventTarget();
  globalThis.EventSource = class {
    constructor(url) { this.url = url; streams.push(this); }
    send(data) { this.onmessage({ data }); }
    close() { this.closed = true; }
  };
  t.after(() => {
    runs.stop();
    build.stop();
    for (const name of ["window", "location", "document", "EventSource"]) delete globalThis[name];
  });
  const signals = [], releases = [], errors = [];
  const options = { onError: error => errors.push(error) };
  const runs = observe("runs", signal => {
    signals.push(signal);
    return new Promise(resolve => releases.push(resolve));
  }, options);
  let builds = 0;
  const build = observe("build:1", async () => { builds++; }, { ...options, complete: () => builds === 2 });
  assert.equal(streams.length, 1);
  const [first] = streams;
  assert.equal(first.url, "/projects/default/api/admin/changes");
  first.send("sync");
  await flush();
  first.send("build:2");
  first.send("runs");
  first.send("runs");
  first.send("runs");
  assert.equal(signals.length, 1);
  assert.equal(builds, 1);
  releases.shift()();
  await flush();
  assert.equal(signals.length, 2);
  releases.shift()();
  await flush();
  assert.equal(signals.length, 2);
  first.send("build:1");
  await flush();
  first.send("build:1");
  assert.equal(builds, 2);
  document.hidden = true;
  document.dispatchEvent(new Event("visibilitychange"));
  assert.equal(first.closed, true);
  first.send("runs");
  assert.equal(signals.length, 2);
  document.hidden = false;
  document.dispatchEvent(new Event("visibilitychange"));
  streams[1].send("ready");
  assert.equal(signals.length, 3);
  runs.stop();
  assert.equal(signals[2].aborted, true);
  assert.equal(streams[1].closed, true);
  releases.shift()();
  await flush();
  assert.deepEqual(errors, []);
});
