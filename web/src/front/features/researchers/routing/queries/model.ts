// 점검 질의의 순수 로직: 평가 세트 가져오기 해석, 로그 후보 → 질의, 종류별 집계.
import type { RoutingExpectation, RoutingQueryCandidate, RoutingQueryImportRequest, RoutingQueryInput, RoutingQueryKind, RoutingQueryPurpose } from "dualcontext_domain/common";

/** 화면이 들고 있는 질의 하나. id null = 아직 저장하지 않은(새 조사원의) 질의, common = 공통 세트(무관 질의 등, 이 카드에서 고치지 않는다). */
export type QueryItem = RoutingQueryInput & { id: number | null; common: boolean };

export type ImportItem = Pick<RoutingQueryImportRequest, "items">["items"][number];
export type ImportSet = { set: string; items: ImportItem[] };
export type ImportParse = { sets: ImportSet[]; skipped: number } | { error: "parse" | "empty" };

type Raw = Record<string, unknown>;
const isExpect = (value: unknown): value is RoutingExpectation => value === "select" || value === "avoid";
const isPurpose = (value: unknown): value is RoutingQueryPurpose => value === "tune" || value === "verify";
const textOf = (raw: Raw) => (typeof raw.text === "string" ? raw.text : typeof raw.query === "string" ? raw.query : "").trim();

/**
 * route-eval-set.json 모양(topics: 조사원 이름 묶음들, allowed: 골라도 되는 조사원)의 기대값.
 * 대상 이름이 topics 에 있으면 select, allowed 에만 있으면 판정하지 않음(null), 둘 다 없으면 avoid.
 */
function expectFromTopics(raw: Raw, target: string): RoutingExpectation | null {
  const topics = Array.isArray(raw.topics) ? (raw.topics as unknown[]).flat(2).map(String) : [];
  const allowed = Array.isArray(raw.allowed) ? (raw.allowed as unknown[]).map(String) : [];
  if (topics.includes(target)) return "select";
  if (allowed.includes(target)) return null;
  return "avoid";
}

/**
 * 가져올 평가 세트(JSON 글)를 해석한다. 받는 모양:
 * - 배열: 항목마다 text|query, 그리고 expect(select|avoid) 또는 route-eval 의 topics · allowed. set · purpose 는 선택.
 * - 객체 { set, items: [...] }.
 * 세트 이름이 없으면 fallbackSet. 목적이 없으면 route-eval 의 calibration 세트만 조정용, 나머지는 확인용.
 */
export function parseImport(text: string, target: string, fallbackSet: string): ImportParse {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return { error: "parse" };
  }
  const outer = !Array.isArray(data) && data && typeof data === "object" ? (data as Raw) : null;
  const list = Array.isArray(data) ? data : outer && Array.isArray(outer.items) ? (outer.items as unknown[]) : null;
  if (!list) return { error: "parse" };
  const outerSet = outer && typeof outer.set === "string" ? outer.set : null;
  const bySet = new Map<string, ImportItem[]>();
  let skipped = 0;
  for (const entry of list) {
    if (!entry || typeof entry !== "object") {
      skipped++;
      continue;
    }
    const raw = entry as Raw;
    const query = textOf(raw);
    const expect = isExpect(raw.expect) ? raw.expect : "topics" in raw || "allowed" in raw ? expectFromTopics(raw, target) : null;
    if (query === "" || expect === null) {
      skipped++;
      continue;
    }
    const set = typeof raw.set === "string" && raw.set !== "" ? raw.set : outerSet ?? fallbackSet;
    const purpose = isPurpose(raw.purpose) ? raw.purpose : set === "calibration" ? "tune" : "verify";
    const expectedOthers = Array.isArray(raw.expectedOthers) ? (raw.expectedOthers as unknown[]).filter((id): id is number => typeof id === "number") : undefined;
    const item: ImportItem = { text: query, expect, purpose, ...(expectedOthers ? { expectedOthers } : {}) };
    bySet.set(set, [...(bySet.get(set) ?? []), item]);
  }
  const sets = [...bySet].map(([set, items]) => ({ set, items }));
  return sets.length === 0 ? { error: "empty" } : { sets, skipped };
}

/** 가져온 항목 → 저장하지 않은 질의(새 조사원이라 서버에 둘 곳이 없을 때). */
export function importToInput(item: ImportItem, set: string, researcherId: number | null): RoutingQueryInput {
  return { researcherId, text: item.text, kind: "imported", purpose: item.purpose ?? "verify", expect: item.expect, expectedOthers: item.expectedOthers ?? [], source: { generator: "import", set } };
}

/** 실행 로그 후보에 작성자가 단 라벨 → 실제 질의. 질의 글은 복사한다(로그는 500건만 남는다). */
export function candidateToInput(candidate: RoutingQueryCandidate, researcherId: number | null, expect: RoutingExpectation, purpose: RoutingQueryPurpose): RoutingQueryInput {
  return { researcherId, text: candidate.query, kind: "real", purpose, expect, expectedOthers: [], source: { generator: "log", runId: candidate.runId, planItem: candidate.planItem } };
}

/** 작성자가 직접 넣는 질의. */
export function manualInput(text: string, researcherId: number | null, expect: RoutingExpectation, purpose: RoutingQueryPurpose): RoutingQueryInput {
  return { researcherId, text: text.trim(), kind: "manual", purpose, expect, expectedOthers: [], source: { generator: "manual" } };
}

/** 종류별 · 목적별 개수(화면 요약). */
export function countQueries(items: QueryItem[]): { kinds: Partial<Record<RoutingQueryKind, number>>; tune: number; verify: number } {
  const kinds: Partial<Record<RoutingQueryKind, number>> = {};
  let tune = 0;
  for (const item of items) {
    kinds[item.kind] = (kinds[item.kind] ?? 0) + 1;
    if (item.purpose === "tune") tune++;
  }
  return { kinds, tune, verify: items.length - tune };
}

/** 점검 요청에 싣는 모양(화면 전용 필드를 뗀다). 같은 글 · 같은 기대의 중복은 하나만 남긴다. */
export function toInputs(items: QueryItem[]): RoutingQueryInput[] {
  const seen = new Set<string>();
  const inputs: RoutingQueryInput[] = [];
  for (const { id: _id, common: _common, ...input } of items) {
    const key = `${input.expect}\u0000${input.text}`;
    if (seen.has(key)) continue;
    seen.add(key);
    inputs.push(input);
  }
  return inputs;
}

/** 이미 들어 있는 질의 글이면 true(같은 로그 후보를 두 번 라벨하지 않게). */
export function hasQuery(items: QueryItem[], text: string): boolean {
  const needle = text.trim();
  return items.some((item) => item.text.trim() === needle);
}
