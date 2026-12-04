import { maxCheckRepeats, type RoutingCheck, type RoutingCheckEstimate, type RoutingCheckRequest, type RoutingCheckStage } from "dualcontext_domain/common";
import { isQueueFull } from "../api/index";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";
import { isTerminal } from "../store/model";

/** 진행 중인 점검을 다시 읽는 간격(ms). */
export const checkPollMs = 1500;
/** 연속 폴링 실패 상한(넘으면 멈추고 실패로 표시한다. 기록 목록 · 다시 읽기로 이어 볼 수 있다). */
export const pollFailureLimit = 5;

export type CheckState = {
  stages: RoutingCheckStage[];
  repeats: number;
  compareBaseline: boolean;
  /** 시작 전 예상 호출 수. 받은 뒤 작성자가 확인해야 시작한다. 설정을 바꾸면 비운다. */
  estimate: RoutingCheckEstimate | null;
  estimateStatus: Status;
  /** 지금 보는 점검(진행 중이면 폴링으로 갱신). */
  current: RoutingCheck | null;
  /** 이 조사원의 최근 점검 기록(서버가 조사원당 최근 N개만 남긴다). */
  history: RoutingCheck[];
  status: Status;
  /** 마지막 시작 · 다시 돌리기가 서버 점검 대기열이 차서(429 check-queue-full) 거절됐다. 다음 시작 시도에서 지운다. */
  queueFull: boolean;
};

/**
 * LLM · 수집 단계까지 도는 점검 작업: 예상 호출 수 → 시작 → 진행률 폴링 → 취소, 기록 목록과 같은 세트 다시 돌리기.
 */
export class CheckModel extends SliceModel<CheckState> {
  /** 폴링 타이머(진행 중인 점검이 있을 때만). 끝난 상태를 받거나 dispose 가 지운다. */
  private timer: unknown = null;
  /** 연속 폴링 실패 수. 성공하면 0, pollFailureLimit 에 닿으면 폴링을 멈춘다. */
  private failures = 0;

  constructor(private readonly ctx: StoreContext) {
    super({ stages: ["embedding", "llm"], repeats: 1, compareBaseline: true, estimate: null, estimateStatus: "idle", current: null, history: [], status: "idle", queueFull: false });
  }

  request(): RoutingCheckRequest {
    const { stages, repeats, compareBaseline } = this.value;
    return { draft: this.ctx.draft(), queries: this.ctx.queryInputs(), stages, repeats, compareBaseline };
  }

  /** 단계 켜고 끄기. 임베딩은 늘 돈다(깔때기의 첫 단계). */
  toggleStage(stage: RoutingCheckStage): void {
    if (stage === "embedding") return;
    this.mutate((s) => {
      s.stages = s.stages.includes(stage) ? s.stages.filter((x) => x !== stage) : (["embedding", "llm", "collect"] as const).filter((x) => x === stage || s.stages.includes(x));
      s.estimate = null;
    });
  }

  setRepeats(repeats: number): void {
    const next = Math.min(maxCheckRepeats, Math.max(1, Math.round(repeats) || 1));
    this.mutate((s) => {
      s.repeats = next;
      s.estimate = null;
    });
  }

  setCompareBaseline(on: boolean): void {
    this.mutate((s) => {
      s.compareBaseline = on;
      s.estimate = null;
    });
  }

  /** 설정 · 질의가 바뀌면 받은 예상을 버린다(다시 받아야 시작할 수 있다). */
  invalidateEstimate(): void {
    if (this.value.estimate !== null || this.value.estimateStatus !== "idle") this.mutate((s) => {
      s.estimate = null;
      s.estimateStatus = "idle";
    });
  }

  async loadEstimate(): Promise<void> {
    this.mutate((s) => void (s.estimateStatus = "running"));
    try {
      const estimate = await this.ctx.api.estimate(this.request());
      this.mutate((s) => {
        s.estimate = estimate;
        s.estimateStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.estimateStatus = "failed"));
    }
  }

  async start(): Promise<void> {
    await this.launch(() => this.ctx.api.startCheck(this.request()));
  }

  /** 시작 · 다시 돌리기 공통: 대기열이 차면(429) 실패가 아니라 queueFull 로 알린다. */
  private async launch(call: () => Promise<RoutingCheck>): Promise<void> {
    this.mutate((s) => {
      s.status = "running";
      s.queueFull = false;
    });
    try {
      this.track(await call());
    } catch (error) {
      const full = isQueueFull(error);
      this.mutate((s) => {
        s.status = full ? "idle" : "failed";
        s.queueFull = full;
      });
    }
  }

  async cancel(): Promise<void> {
    const current = this.value.current;
    if (!current || isTerminal(current.status)) return;
    try {
      await this.ctx.api.cancelCheck(current.id);
      await this.poll(current.id);
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }

  async rerun(id: number): Promise<void> {
    await this.launch(() => this.ctx.api.rerunCheck(id));
  }

  async loadHistory(): Promise<void> {
    const id = this.ctx.draft().id;
    if (id === null) return;
    try {
      const history = await this.ctx.api.listChecks(id);
      this.mutate((s) => {
        s.history = history;
        if (!s.current && history.length > 0) s.current = history[0];
      });
      const current = this.value.current;
      if (current && !isTerminal(current.status)) this.schedulePoll(current.id);
    } catch {
      // 기록 목록은 보조 정보다. 실패해도 점검은 쓸 수 있다.
    }
  }

  /** id 로 점검 하나를 읽어 본다(개선 재측정 기록의 전 · 후 점검 다시 열기). 기록 목록 맨 앞에 둔다. */
  async open(id: number): Promise<void> {
    try {
      this.track(await this.ctx.api.getCheck(id));
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }

  /** 기록 중 하나를 본다. */
  select(id: number): void {
    const check = this.value.history.find((entry) => entry.id === id);
    if (!check) return;
    this.mutate((s) => void (s.current = check));
    if (!isTerminal(check.status)) this.schedulePoll(check.id);
  }

  private track(check: RoutingCheck): void {
    this.mutate((s) => {
      s.current = check;
      s.history = [check, ...s.history.filter((entry) => entry.id !== check.id)];
      s.status = isTerminal(check.status) ? "done" : "running";
      s.estimate = null;
      s.estimateStatus = "idle";
    });
    if (!isTerminal(check.status)) this.schedulePoll(check.id);
  }

  private schedulePoll(id: number): void {
    if (this.timer !== null) this.ctx.timers.clearTimeout(this.timer);
    this.timer = this.ctx.timers.setTimeout(() => {
      this.timer = null;
      void this.poll(id);
    }, checkPollMs);
  }

  private async poll(id: number): Promise<void> {
    try {
      const check = await this.ctx.api.getCheck(id);
      this.failures = 0;
      this.mutate((s) => {
        if (s.current?.id === id) s.current = check;
        s.history = s.history.map((entry) => (entry.id === id ? check : entry));
        if (s.current?.id === id) s.status = isTerminal(check.status) ? "done" : "running";
      });
      if (!isTerminal(check.status) && this.value.current?.id === id) this.schedulePoll(id);
    } catch {
      if (this.value.current?.id !== id) return;
      if (++this.failures < pollFailureLimit) this.schedulePoll(id);
      else this.mutate((s) => void (s.status = "failed"));
    }
  }

  dispose(): void {
    if (this.timer !== null) this.ctx.timers.clearTimeout(this.timer);
    this.timer = null;
  }
}
