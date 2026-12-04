import type { EmbeddingCheckResponse, LintResult } from "dualcontext_domain/common";
import { isAbort } from "../api/index";
import { SliceModel } from "../kit/slice";
import type { StoreContext } from "../store/context";

/** 타이핑이 멈춘 뒤 다시 계산하기까지 기다리는 시간(ms). */
export const liveDebounceMs = 700;

export type LiveState = {
  /** pending = 입력이 바뀌어 기다리는 중, running = 계산 중. */
  status: "idle" | "pending" | "running" | "done" | "failed";
  lint: LintResult | null;
  embedding: EmbeddingCheckResponse | null;
  /** 결과가 계산된 초안 · 질의 지문. 지금 지문과 다르면 화면은 결과를 「이전 입력 기준」으로 표시한다. */
  computedFor: string | null;
  /** 지금까지 시작한 계산 수 · 취소한 계산 수(진단 · 시험용, 카드 상점 수명 동안 늘기만 한다). */
  started: number;
  aborted: number;
};

/**
 * 정적 검사 + 임베딩 단계 자동 재계산. 글을 고칠 때마다 schedule(key) 를 부르면 마지막 입력 뒤 liveDebounceMs 를 기다려
 * 한 번만 계산하고, 그 사이 시작된 이전 계산은 AbortController 로 취소한다. 늦게 도착한 이전 응답은 순번으로 버린다.
 */
export class LiveModel extends SliceModel<LiveState> {
  /** 대기 중인 타이머(없으면 null). 다음 schedule · dispose 가 지운다. */
  private timer: unknown = null;
  /** 진행 중인 계산의 취소기(없으면 null). 다음 계산 시작 · dispose 가 취소한다. */
  private controller: AbortController | null = null;
  /** 마지막으로 시작한 계산 순번. 응답의 순번이 이와 다르면 버린다. */
  private sequence = 0;
  private pendingKey: string | null = null;

  constructor(private readonly ctx: StoreContext) {
    super({ status: "idle", lint: null, embedding: null, computedFor: null, started: 0, aborted: 0 });
  }

  /** 입력이 바뀌었다. key 는 초안 · 질의 지문(같으면 무시). */
  schedule(key: string): void {
    if (key === this.pendingKey || (key === this.value.computedFor && this.timer === null && this.controller === null)) return;
    this.pendingKey = key;
    if (this.timer !== null) this.ctx.timers.clearTimeout(this.timer);
    this.timer = this.ctx.timers.setTimeout(() => {
      this.timer = null;
      void this.run(key);
    }, liveDebounceMs);
    if (this.value.status !== "pending") this.mutate((s) => void (s.status = "pending"));
  }

  /** 기다리지 않고 지금 계산한다(다시 계산 버튼). */
  refresh(key: string): Promise<void> {
    if (this.timer !== null) this.ctx.timers.clearTimeout(this.timer);
    this.timer = null;
    this.pendingKey = key;
    return this.run(key);
  }

  private async run(key: string): Promise<void> {
    if (this.controller) {
      this.controller.abort();
      this.mutate((s) => void s.aborted++);
    }
    const controller = new AbortController();
    this.controller = controller;
    const sequence = ++this.sequence;
    this.mutate((s) => {
      s.status = "running";
      s.started++;
    });
    const draft = this.ctx.draft();
    const queries = this.ctx.queryInputs();
    try {
      const [lint, embedding] = await Promise.all([
        this.ctx.api.lint(draft, controller.signal),
        queries.length > 0 ? this.ctx.api.embeddingCheck({ draft, queries }, controller.signal) : Promise.resolve(null)
      ]);
      if (sequence !== this.sequence) return;
      this.mutate((s) => {
        s.lint = lint;
        s.embedding = embedding;
        s.computedFor = key;
        s.status = "done";
      });
    } catch (error) {
      if (sequence !== this.sequence || isAbort(error)) return;
      this.mutate((s) => {
        s.status = "failed";
        s.computedFor = key;
      });
    } finally {
      if (this.controller === controller) this.controller = null;
      if (this.pendingKey === key && sequence === this.sequence) this.pendingKey = null;
    }
  }

  /** 타이머와 진행 중인 계산을 모두 멈춘다(상점을 버릴 때). */
  dispose(): void {
    if (this.timer !== null) this.ctx.timers.clearTimeout(this.timer);
    this.timer = null;
    this.controller?.abort();
    this.controller = null;
    this.sequence++;
  }
}
