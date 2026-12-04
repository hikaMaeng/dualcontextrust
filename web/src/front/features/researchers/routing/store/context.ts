import type { ResearcherDraft, RoutingQueryInput } from "dualcontext_domain/common";
import type { AuthoringApi } from "../api/index";

/** 시험에서 가짜 시계로 바꾸는 타이머. */
export type Timers = {
  setTimeout: (fn: () => void, ms: number) => unknown;
  clearTimeout: (handle: unknown) => void;
};

export const realTimers: Timers = {
  setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout: (handle) => globalThis.clearTimeout(handle as ReturnType<typeof setTimeout>)
};

/**
 * 하위 모델이 함께 읽는 것: API, 지금 초안, 지금 질의 세트(점검 요청에 그대로 싣는다), 타이머.
 * 하위 모델은 서로를 직접 잡지 않고 이 함수들로만 읽는다.
 */
export type StoreContext = {
  api: AuthoringApi;
  draft: () => ResearcherDraft;
  queryInputs: () => RoutingQueryInput[];
  timers: Timers;
};

/** 비동기 작업 하나의 상태. */
export type Status = "idle" | "running" | "done" | "failed";
