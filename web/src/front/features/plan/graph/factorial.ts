export const factors = ["p", "w", "d", "e"] as const;
export const combinations = ["pw", "pd", "pe", "wd", "we", "de"] as const;
export const arms = Array.from({ length: 16 }, (_, i) =>
  factors.map((factor, j) => factor + ((i >> (3 - j)) & 1)).join(""));
export const metrics = ["context", "answer"] as const;
type Measures<T> = Record<(typeof metrics)[number], T>;
type Arm = Measures<{ passed: number; rate: number }>;
type Contrast = Measures<{ delta: number; ci95: [number, number] }>;

export type FactorialSummary = {
  n: number;
  arms: Record<string, Arm>;
  standalone: Record<string, Contrast>;
  effects: Record<string, Contrast>;
  interactions: Record<string, Contrast>;
};

export type Factorial = {
  manifest_id: string;
  planned_runs: number;
  valid_runs: number;
  complete: boolean;
  overall: FactorialSummary | null;
  families: Record<string, FactorialSummary>;
};

const object = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === "object" && !Array.isArray(v);
const count = (v: unknown): v is number => Number.isSafeInteger(v) && Number(v) >= 0;
const close = (v: unknown, expected: number) =>
  typeof v === "number" && Number.isFinite(v) && Math.abs(v - expected) < 1e-9;
const sign = (arm: string, key: string) => arm.includes(key + "1") ? 1 : -1;

// Check the displayed contrasts against the 16 raw pass counts. Only the report has the paired bootstrap bounds.
function summary(value: unknown): value is FactorialSummary {
  if (!object(value) || !count(value.n) || !value.n || !object(value.arms)
    || Object.keys(value.arms).length !== 16) return false;
  const n = value.n;
  for (const metric of metrics) {
    const rates: Record<string, number> = {};
    for (const key of arms) {
      const row = value.arms[key];
      if (!object(row)) return false;
      const score = row[metric];
      if (!object(score) || !count(score.passed) || score.passed > n || !close(score.rate, score.passed / n)) return false;
      rates[key] = score.passed / n;
    }
    for (const group of ["standalone", "effects", "interactions"] as const) {
      const entries = value[group];
      const keys = group === "interactions" ? combinations : factors;
      if (!object(entries) || Object.keys(entries).length !== keys.length) return false;
      for (const key of keys) {
        const row = entries[key];
        if (!object(row)) return false;
        const score = row[metric];
        const limit = group === "interactions" ? 2 : 1;
        const expected = group === "standalone"
          ? rates[arms[0].replace(key + "0", key + "1")] - rates[arms[0]]
          : arms.reduce((total, arm) => total + rates[arm] * sign(arm, key[0])
            * (group === "interactions" ? sign(arm, key[1]) : 1), 0) / (group === "interactions" ? 4 : 8);
        if (!object(score) || !close(score.delta, expected) || !Array.isArray(score.ci95)
          || score.ci95.length !== 2 || score.ci95[0] > score.ci95[1]
          || !score.ci95.every((x) => Number.isFinite(x) && Math.abs(x) <= limit)) return false;
      }
    }
  }
  return true;
}

export function factorial(value: unknown): value is Factorial {
  if (!object(value) || typeof value.manifest_id !== "string" || !value.manifest_id
    || typeof value.complete !== "boolean" || !count(value.planned_runs) || value.planned_runs === 0
    || value.planned_runs % 16 || !count(value.valid_runs) || value.valid_runs > value.planned_runs
    || !object(value.families)) return false;
  const families = Object.values(value.families);
  if (!value.complete) return value.overall === null && families.length === 0;
  return value.planned_runs === value.valid_runs && summary(value.overall)
    && value.overall.n * 16 === value.planned_runs && families.every(summary)
    && families.reduce((n, group) => n + group.n, 0) === value.overall.n;
}

export function points(delta: number) {
  const scaled = Number((delta * 100).toFixed(2));
  return (scaled > 0 ? "+" : "") + scaled.toFixed(2);
}
