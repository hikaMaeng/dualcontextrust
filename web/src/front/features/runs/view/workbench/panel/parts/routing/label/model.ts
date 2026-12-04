// 실행 로그 라우팅 표의 라벨 줄을 만드는 순수 로직.
import type { RoutingTrace } from "dualcontext_domain/common";

export type LabelRow = {
  name: string;
  /** 조사원 id. 실행 뒤 이름이 바뀌었거나 지워졌으면 null(라벨을 달 수 없다). */
  id: number | null;
  selected: boolean;
  score: number | null;
};

/**
 * 라벨을 달 조사원 줄: 라우팅 점수표의 조사원 + 실제로 쓰인(쌍에 있는) 조사원. 점수표가 비면(키워드 · LLM 만 쓴 라우팅) 모든 조사원을 후보로 둔다.
 * 순서: 선택된 것 먼저, 그다음 점수 높은 순, 이름 순.
 */
export function labelRows(routing: RoutingTrace | null | undefined, used: string[], researchers: { id: number; name: string }[]): LabelRow[] {
  const ids = new Map(researchers.map((r) => [r.name, r.id]));
  const rows = new Map<string, LabelRow>();
  for (const entry of routing?.researchers ?? []) rows.set(entry.name, { name: entry.name, id: ids.get(entry.name) ?? null, selected: entry.selected, score: entry.score });
  for (const name of used) {
    const row = rows.get(name);
    if (row) row.selected = true;
    else rows.set(name, { name, id: ids.get(name) ?? null, selected: true, score: null });
  }
  if ((routing?.researchers ?? []).length === 0) {
    for (const r of researchers) if (!rows.has(r.name)) rows.set(r.name, { name: r.name, id: r.id, selected: false, score: null });
  }
  return [...rows.values()].sort((a, b) => Number(b.selected) - Number(a.selected) || (b.score ?? -1) - (a.score ?? -1) || a.name.localeCompare(b.name));
}
