// 단일 질의 미리보기(초안 포함)의 순수 로직: 갈래 정렬 · 초안 행 찾기.
import type { RouterPreviewCandidate, RouterPreviewDraftResponse } from "dualcontext_domain/common";

export type Lane = RouterPreviewDraftResponse["candidates"][number];

/** 초안이 들어 있는 갈래를 앞에, 갈래 안은 순위(없으면 뒤) → 점수 높은 순. 질의 · 하위 질문 순서는 그대로 둔다. */
export function orderLanes(lanes: Lane[]): Lane[] {
  const byRank = (a: RouterPreviewCandidate, b: RouterPreviewCandidate) => (a.rank ?? Infinity) - (b.rank ?? Infinity) || (b.score ?? -1) - (a.score ?? -1) || a.name.localeCompare(b.name);
  const sorted = lanes.map((lane) => ({ ...lane, items: [...lane.items].sort(byRank) }));
  const asked = [...new Set(lanes.map((lane) => lane.asked))];
  return asked.flatMap((question) => {
    const group = sorted.filter((lane) => lane.asked === question);
    return [...group.filter((lane) => lane.items.some((item) => item.draft)), ...group.filter((lane) => !lane.items.some((item) => item.draft))];
  });
}

/** 초안 후보 행(갈래마다 하나 이하). 초안이 후보에 없으면(개별 라우터 · 데이터셋 준비 전) 빈 배열. */
export function draftVerdicts(lanes: Lane[]): { asked: string; group: string; item: RouterPreviewCandidate }[] {
  return lanes.flatMap((lane) => lane.items.filter((item) => item.draft).map((item) => ({ asked: lane.asked, group: lane.group, item })));
}
