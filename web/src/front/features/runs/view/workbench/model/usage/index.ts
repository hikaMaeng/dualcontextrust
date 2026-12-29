import type { RunUsage, TextSize, UsageEntry, UsageRequest } from "dualcontext_domain/common";
import { runNodeKey } from "dualcontext_domain/common";

/**
 * 장부의 노드 키가 그래프의 어느 노드에 속하는가. 중복 정리(dedupe:<라운드>:…)는 그래프에 노드가 없어 그 후보를 낸 쪽에 싣는다:
 * 처음 계획이면 질의 분해, 보강 라운드면 그것을 요구한 평가. 그 밖의 키는 그래프 노드 id 와 같다(query 포함).
 */
export function graphNodeKey(node: string): string {
  const dedupe = /^dedupe:(\d+):/.exec(node);
  if (!dedupe) return node;
  const round = Number(dedupe[1]);
  return round === 0 ? runNodeKey.analyze : runNodeKey.evaluate(round - 1);
}

function group<T extends { node: string }>(items: T[]) {
  const index = new Map<string, T[]>();
  for (const item of items) {
    const key = graphNodeKey(item.node);
    const list = index.get(key);
    if (list) list.push(item);
    else index.set(key, [item]);
  }
  return index;
}

function indexUsage(usage: RunUsage) {
  return { entries: group(usage.entries), requests: group(usage.requests), materials: group(usage.materials) };
}

const indexes = new WeakMap<RunUsage, ReturnType<typeof indexUsage>>();
function byNode(usage: RunUsage) {
  let index = indexes.get(usage);
  if (!index) indexes.set(usage, index = indexUsage(usage));
  return index;
}

export const entriesOf = (usage: RunUsage | null | undefined, nodeId: string): UsageEntry[] =>
  usage ? byNode(usage).entries.get(nodeId) ?? [] : [];

export type NodeUsageOf = { entries: UsageEntry[]; requests: UsageRequest[]; context?: { usage: RunUsage; size: TextSize; materials: RunUsage["materials"] } };

/** 그래프 노드 하나의 몫: 합계 항목 · 요청 · 만든 컨텍스트(와 건넨 자료). 토큰 표시(TokenBadges)의 입력이다. */
export function usageOf(usage: RunUsage | null | undefined, nodeId: string): NodeUsageOf {
  const size = usage?.contexts[nodeId];
  return {
    entries: entriesOf(usage, nodeId),
    requests: usage ? byNode(usage).requests.get(nodeId) ?? [] : [],
    ...(usage && size ? { context: { usage, size, materials: byNode(usage).materials.get(nodeId) ?? [] } } : {})
  };
}
