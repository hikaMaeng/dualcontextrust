// 시험용 가짜: 손으로 돌리는 타이머, 부분만 채운 API, 기본 초안 · 결과. 시험 파일만 가져온다.
import type { ResearcherDraft, RoutingCheck, RoutingCheckMetrics, RoutingCheckResult } from "dualcontext_domain/common";
import type { AuthoringApi } from "../api/index";
import type { StoreContext, Timers } from "./context";

export type ManualTimers = Timers & { pending: () => number; runAll: () => void };

/** setTimeout 을 모아 두었다가 runAll 로 한꺼번에 부른다(시간은 흐르지 않는다). */
export function manualTimers(): ManualTimers {
  let next = 1;
  const queue = new Map<number, () => void>();
  return {
    setTimeout: (fn) => {
      const id = next++;
      queue.set(id, fn);
      return id;
    },
    clearTimeout: (handle) => void queue.delete(handle as number),
    pending: () => queue.size,
    runAll: () => {
      const fns = [...queue.values()];
      queue.clear();
      for (const fn of fns) fn();
    }
  };
}

/** 쓰지 않는 메서드는 부르면 실패하는 API. */
export function fakeApi(overrides: Partial<AuthoringApi>): AuthoringApi {
  return new Proxy(overrides as AuthoringApi, {
    get: (target, key) => (key in target ? target[key as keyof AuthoringApi] : () => Promise.reject(new Error(`unexpected api call: ${String(key)}`)))
  });
}

export const baseDraft: ResearcherDraft = { id: 7, name: "법령", description: "법령 조문 해석", keywords: ["법"], type: "pgvector", config: { datasetId: 1, topK: 3 }, groupId: 1, enabled: true, router: null, routing: null };

export function metrics(over: Partial<RoutingCheckMetrics> = {}): RoutingCheckMetrics {
  return { queries: 0, positiveSelectRate: null, neighborFalseRate: null, unrelatedFalseRate: null, materialReachRate: null, stolen: [], generatedOnly: false, ...over };
}

export function result(over: Partial<RoutingCheckMetrics> = {}): RoutingCheckResult {
  return { rows: [], metrics: { all: metrics(over), tune: metrics(over), verify: metrics(over) }, baseline: null };
}

export function check(id: number, status: RoutingCheck["status"], draft: ResearcherDraft = baseDraft): RoutingCheck {
  return {
    id, researcherId: draft.id, status, progress: { done: status === "done" ? 2 : 0, total: 2 },
    snapshot: { draft, group: { id: 1, name: "기본" }, router: { id: 1, name: "기본", stage: { steps: [] } }, embeddingModel: "e", chatModel: "c", stages: ["embedding"], repeats: 1, queries: [], compared: [], fingerprint: "f" },
    result: status === "done" ? result() : null, error: null, stale: false, createdAt: "2026-11-27T00:00:00Z", finishedAt: null
  };
}

export function context(api: AuthoringApi, timers: Timers, draft: ResearcherDraft = baseDraft): StoreContext {
  return { api, timers, draft: () => draft, queryInputs: () => [] };
}

/** 대기 중인 프라미스 콜백을 모두 흘려보낸다. */
export const flush = () => new Promise<void>((resolve) => setImmediate(resolve));
