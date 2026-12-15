import test from "node:test";
import assert from "node:assert/strict";
import { arms, combinations, factorial, factors, points } from "../src/front/features/plan/graph/factorial.ts";

// All questions have the same outcome. Context passes on D xor E and answer passes on P and W.
function fixture() {
  function group(n) {
    const score = (yes) => ({ passed: yes ? n : 0, rate: Number(yes) });
    const effect = (delta) => ({ delta, ci95: [delta, delta] });
    const measures = (context, answer) => ({ context: effect(context), answer: effect(answer) });
    return {
      n,
      arms: Object.fromEntries(arms.map((arm) => [arm, {
        context: score(arm.includes("d1") !== arm.includes("e1")),
        answer: score(arm.startsWith("p1w1"))
      }])),
      standalone: Object.fromEntries(factors.map((key) => [key, measures("de".includes(key) ? 1 : 0, 0)])),
      effects: Object.fromEntries(factors.map((key) => [key, measures(0, "pw".includes(key) ? 0.5 : 0)])),
      interactions: Object.fromEntries(combinations.map((key) => [key, measures(key === "de" ? -2 : 0, key === "pw" ? 1 : 0)]))
    };
  }
  return { manifest_id: "fixture", complete: true, valid_runs: 64, planned_runs: 64,
    overall: group(4), families: { A: group(1), B: group(3) } };
}

test("all 16 arms, standalone changes, marginal effects and interactions agree", () => {
  assert.equal(new Set(arms).size, 16);
  assert.equal(factorial(fixture()), true);
  assert.equal(points(-2), "-200.00");
  assert.equal(points(0.01234), "+1.23");
  assert.equal(points(-0), "0.00");
});

test("reject missing arms, inconsistent results, wrong denominators or invalid bounds", () => {
  for (const change of [
    (x) => delete x.overall.arms.p0w0d0e1,
    (x) => x.overall.arms.p0w0d0e0.context.passed++,
    (x) => x.overall.standalone.d.context.delta = 0.5,
    (x) => x.overall.effects.p.answer.delta = 1,
    (x) => x.overall.interactions.de.context.delta = -1,
    (x) => x.families.A.effects.w.answer.ci95 = [0.75, 0.25],
    (x) => x.families.A.standalone.e.answer.ci95 = ["0", 0.5],
    (x) => delete x.families.B,
    (x) => x.valid_runs--
  ]) {
    const report = fixture();
    change(report);
    assert.equal(factorial(report), false);
  }
});

test("incomplete reports may display progress but cannot present estimates", () => {
  const result = { ...fixture(), complete: false, valid_runs: 63 };
  assert.equal(factorial(result), false);
  assert.equal(factorial({ ...result, overall: null, families: {} }), true);
});
