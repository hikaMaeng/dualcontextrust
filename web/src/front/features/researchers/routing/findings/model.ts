// 분석 기록의 순수 로직: 대상(조사원 · 소속 그룹 · 그룹 라우터), 정렬, 작성자 입력, 개선 재측정 기록.
import type { FindingStatus, FindingTargetKind, ResearcherDraft, ResearcherGroup, RouterInstance, RoutingFinding, RoutingFindingInput } from "dualcontext_domain/common";

export type FindingTarget = { kind: FindingTargetKind; id: number; name: string };

const statusOrder: Record<FindingStatus, number> = { open: 0, applied: 1, disproved: 2 };

/**
 * 이 카드가 읽는 기록 대상: 저장된 조사원 자신, 소속 그룹, 그 그룹의 조사원 선택 라우터. 새 조사원(id 없음)도 그룹 · 라우터 기록은 본다.
 * 그룹 · 라우터 목록에 없으면(지워짐) 그 대상은 뺀다.
 */
export function targetsFor(draft: Pick<ResearcherDraft, "id" | "name" | "groupId">, groups: ResearcherGroup[], routers: RouterInstance[]): FindingTarget[] {
  const targets: FindingTarget[] = [];
  if (draft.id !== null) targets.push({ kind: "researcher", id: draft.id, name: draft.name });
  const group = groups.find((entry) => entry.id === draft.groupId);
  if (group) {
    targets.push({ kind: "group", id: group.id, name: group.name });
    const router = routers.find((entry) => entry.id === group.routerId);
    if (router) targets.push({ kind: "router", id: router.id, name: router.name });
  }
  return targets;
}

/** 기록의 대상 이름(대상 목록에 없으면 null). */
export function targetOf(finding: RoutingFinding, targets: FindingTarget[]): FindingTarget | null {
  return targets.find((target) => target.kind === finding.target.kind && target.id === finding.target.id) ?? null;
}

/** 여러 대상의 목록을 합친다(같은 id 는 하나). 열린 기록 먼저, 그 안에서는 최근 것 먼저. */
export function sortFindings(items: RoutingFinding[]): RoutingFinding[] {
  const unique = [...new Map(items.map((item) => [item.id, item])).values()];
  return unique.sort((a, b) => statusOrder[a.status] - statusOrder[b.status] || (a.updatedAt < b.updatedAt ? 1 : a.updatedAt > b.updatedAt ? -1 : 0));
}

/** 작성 화면에서 올리는 기록. 작성 시점의 설정(설명 · 키워드 · 라우팅 프로필 · 그룹)을 함께 남긴다. */
export function findingInput(target: Pick<FindingTarget, "kind" | "id">, draft: ResearcherDraft, observation: string, author: string): RoutingFindingInput {
  return {
    target: { kind: target.kind, id: target.id },
    observation: observation.trim(),
    evidence: { runIds: [], queries: [], reports: [] },
    settings: { researcherId: draft.id, name: draft.name, description: draft.description, keywords: draft.keywords, groupId: draft.groupId, routing: draft.routing ?? null },
    author,
    status: "open"
  };
}

export function countOpen(items: RoutingFinding[]): number {
  return items.filter((item) => item.status === "open").length;
}

/** 개선 재측정 기록(settings.kind = "improvement-measure"): 전 · 후 점검 id 와 확인용 지표를 서버에 남겨 다시 열어 본다. */
export const measureKind = "improvement-measure";
export type MeasureRecord = {
  kind: typeof measureKind;
  diagnosis: string;
  /** 제안을 받은 점검. */
  sourceCheckId: number | null;
  beforeCheckId: number;
  afterCheckId: number;
  stages: string[];
  verify: { before: unknown; after: unknown };
  worsened: string[];
  proposal: unknown;
};

/** 기록이 개선 재측정이면 그 내용(아니면 null). */
export function measureOf(finding: RoutingFinding): MeasureRecord | null {
  const s = finding.settings as Partial<MeasureRecord> | null;
  if (!s || s.kind !== measureKind || typeof s.beforeCheckId !== "number" || typeof s.afterCheckId !== "number") return null;
  return {
    kind: measureKind, diagnosis: String(s.diagnosis ?? ""), sourceCheckId: typeof s.sourceCheckId === "number" ? s.sourceCheckId : null,
    beforeCheckId: s.beforeCheckId, afterCheckId: s.afterCheckId, stages: Array.isArray(s.stages) ? s.stages.map(String) : [],
    verify: s.verify ?? { before: null, after: null }, worsened: Array.isArray(s.worsened) ? s.worsened.map(String) : [], proposal: s.proposal ?? null
  };
}

/** 개선 재측정 결과를 분석 기록 입력으로(대상: 저장된 조사원). observation 은 기계가 만든 요약 한 줄이다. */
export function measureInput(researcherId: number, record: Omit<MeasureRecord, "kind">, author: string): RoutingFindingInput {
  const settings: MeasureRecord = { kind: measureKind, ...record };
  return {
    target: { kind: "researcher", id: researcherId },
    observation: `${measureKind} ${record.diagnosis}: #${record.beforeCheckId} -> #${record.afterCheckId}${record.worsened.length > 0 ? ` (verify worse: ${record.worsened.join(", ")})` : ""}`,
    evidence: { runIds: [], queries: [], reports: [] },
    settings: settings as unknown as Record<string, unknown>,
    author,
    status: "open"
  };
}
