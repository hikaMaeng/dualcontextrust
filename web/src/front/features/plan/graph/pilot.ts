import { object, parseDraft, type Definition } from "./model";

export type Experiment = { arms: [string, Definition][]; config: Record<string, unknown> | null };
type Scores = { baseline_pass: number; candidate_pass: number; wrong_to_right: number; right_to_wrong: number };
type Summary = { planned: number; paired: number; context: Scores; answer: Scores };
export type Comparison = {
  baseline: string; candidate: string; complete: boolean;
  overall: Summary; families: Record<string, Summary>;
};

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function summary(value: unknown): value is Summary {
  if (!object(value) || !count(value.paired) || !count(value.planned) || value.paired > value.planned) return false;
  const paired = value.paired;
  return [value.context, value.answer].every((metric) => object(metric)
    && [metric.baseline_pass, metric.candidate_pass, metric.wrong_to_right, metric.right_to_wrong]
      .every((n) => count(n) && n <= paired));
}

export function comparison(value: unknown): value is Comparison {
  return object(value) && typeof value.baseline === "string" && typeof value.candidate === "string"
    && typeof value.complete === "boolean" && summary(value.overall) && object(value.families)
    && Object.values(value.families).every(summary);
}

export function experiment(value: unknown): Experiment | null {
  if (!object(value)) return null;
  const spec = object(value.spec) ? value.spec : value;
  const importArms = object(spec.arms);
  const entries = Object.entries(importArms ? spec.arms as Record<string, unknown> : { graph: spec });
  const arms: Experiment["arms"] = [];
  for (const [key, body] of entries) {
    const definition = parseDraft(JSON.stringify(body));
    if (!definition || !Object.values(definition).some(Boolean)) return null;
    arms.push([key, definition]);
  }
  return arms.length ? { arms, config: importArms && object(spec.config) ? spec.config : null } : null;
}

// The server fills defaults for fields omitted by the spec. Compare supplied fields only.
function matches(expected: unknown, current: unknown): boolean {
  if (Array.isArray(expected)) {
    return Array.isArray(current) && expected.length === current.length
      && expected.every((value, index) => matches(value, current[index]));
  }
  if (object(expected)) {
    return object(current) && Object.keys(expected).every((key) =>
      Object.hasOwn(current, key) && matches(expected[key], current[key]));
  }
  return Object.is(expected, current);
}

export function differences(expected: Record<string, unknown>, current: Record<string, unknown>) {
  return Object.keys(expected).filter((key) => !matches(expected[key], current[key]));
}
