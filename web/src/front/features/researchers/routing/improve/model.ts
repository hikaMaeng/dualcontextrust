// 개선 제안의 순수 로직: 제안 → 초안 · 폼 패치, 전/후 지표 비교, 확인용 악화 판정.
import type { ImprovementDiagnosis, ImprovementSuggestion, ResearcherDraft, RoutingCheckMetrics, RoutingCheckResult, RoutingCheckRow } from "dualcontext_domain/common";
import { countUndecided } from "../funnel/model";

export type MetricsSet = Pick<RoutingCheckResult, "metrics">["metrics"];
export type Proposal = ImprovementSuggestion["proposal"];
export type DraftPatch = Partial<Pick<ResearcherDraft, "description" | "keywords" | "routing">>;

/** 제안을 폼 패치로(note 는 라우터 설정 제안이라 폼에 넣지 않는다). 바꿀 것이 없으면 null. */
export function proposalPatch(proposal: Proposal): DraftPatch | null {
  const patch: DraftPatch = {
    ...(proposal.description !== undefined ? { description: proposal.description } : {}),
    ...(proposal.keywords !== undefined ? { keywords: proposal.keywords } : {}),
    ...(proposal.routing !== undefined ? { routing: proposal.routing } : {})
  };
  return Object.keys(patch).length > 0 ? patch : null;
}

/** 제안을 적용한 초안(재측정용, 저장하지 않는다). */
export function applyProposal(draft: ResearcherDraft, proposal: Proposal): ResearcherDraft {
  return { ...draft, ...(proposalPatch(proposal) ?? {}) };
}

/** 비교하는 지표와 좋아지는 방향. */
export const metricKeys = ["positiveSelectRate", "neighborFalseRate", "unrelatedFalseRate", "materialReachRate", "stolen"] as const;
export type MetricKey = (typeof metricKeys)[number];
const higherIsBetter: Record<MetricKey, boolean> = { positiveSelectRate: true, neighborFalseRate: false, unrelatedFalseRate: false, materialReachRate: true, stolen: false };

/** 같다고 보는 차이(비율의 반올림 오차). */
export const metricEpsilon = 1e-9;

export function metricValue(metrics: RoutingCheckMetrics, key: MetricKey): number | null {
  return key === "stolen" ? metrics.stolen.length : metrics[key];
}

export type MetricDelta = { key: MetricKey; before: number | null; after: number | null; change: "better" | "worse" | "same" | "n/a" };

/** 지표별 전/후와 방향. 한쪽이라도 null 이면 n/a. */
export function compareMetrics(before: RoutingCheckMetrics, after: RoutingCheckMetrics): MetricDelta[] {
  return metricKeys.map((key) => {
    const a = metricValue(before, key);
    const b = metricValue(after, key);
    if (a === null || b === null) return { key, before: a, after: b, change: "n/a" as const };
    const diff = b - a;
    if (Math.abs(diff) <= metricEpsilon) return { key, before: a, after: b, change: "same" as const };
    return { key, before: a, after: b, change: diff > 0 === higherIsBetter[key] ? ("better" as const) : ("worse" as const) };
  });
}

/** 확인용 질의에서 하나라도 나빠진 지표(개선 제안은 조정용만 보므로 이것이 과적합 신호다). */
export function verifyWorsened(before: MetricsSet, after: MetricsSet): MetricKey[] {
  if (before.verify.queries === 0) return [];
  return compareMetrics(before.verify, after.verify).filter((delta) => delta.change === "worse").map((delta) => delta.key);
}

/**
 * 개선 없음: 조정용 · 확인용 어느 지표도 좋아지지 않았다(같음 · 비교 불가 · 나빠짐뿐). 전 · 후가 모두 0 이라 나빠짐이 잡히지 않는 경우도
 * 화면이 「개선 없음」으로 말하게 한다.
 */
export function noImprovement(before: MetricsSet, after: MetricsSet): boolean {
  return !(["tune", "verify"] as const).some((scope) => compareMetrics(before[scope], after[scope]).some((delta) => delta.change === "better"));
}

/** 지표 값을 글로(비율은 백분율, 빼앗긴 질의는 개수). */
export function formatMetric(key: MetricKey, value: number | null): string {
  if (value === null) return "-";
  return key === "stolen" ? String(value) : `${Math.round(value * 1000) / 10}%`;
}

/**
 * 재측정에 LLM 단계가 필요한가: 진단이 LLM 거절이거나, 임베딩 단계 측정에 LLM 없이 판정할 수 없는 행(undecided)이 있으면
 * 임베딩 수치만으로는 전 · 후를 말할 수 없다.
 */
export function needsLlm(diagnosis: ImprovementDiagnosis, rowSets: RoutingCheckRow[][]): boolean {
  return diagnosis === "llm-rejected" || rowSets.some((rows) => countUndecided(rows) > 0);
}
