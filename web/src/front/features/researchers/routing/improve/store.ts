import type { ImprovementSuggestion, RoutingCheck, RoutingCheckRequest, RoutingFinding, RoutingFindingInput } from "dualcontext_domain/common";
import { isQueueFull } from "../api/index";
import { measureInput } from "../findings/model";
import { waitForCheck } from "../funnel/poll";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";
import { applyProposal, needsLlm, verifyWorsened, type MetricKey, type MetricsSet } from "./model";

/** 재측정 작성 주체(분석 기록의 author). */
export const measureAuthor = "admin-ui:improve";

export type Measure = {
  status: Status;
  /** embedding = 임베딩 단계 동기 측정, check = LLM 단계까지 도는 점검 두 개(전 · 후). */
  mode: "embedding" | "check";
  before: MetricsSet | null;
  after: MetricsSet | null;
  worsened: MetricKey[];
  /** check 모드의 전 · 후 점검 id(진행 중에도 채워진다). */
  checks: { before: number; after: number } | null;
  /** 전 · 후 점검 진행률(done/total 합). */
  progress: { done: number; total: number } | null;
  /** 전 · 후 점검 id 와 확인용 지표를 남긴 분석 기록 id. 새 조사원이면 대상이 없어 남기지 않는다(null). */
  findingId: number | null;
  recordFailed: boolean;
  /** LLM 점검 시작이 서버 대기열이 차서(429) 거절됐다. */
  queueFull: boolean;
};

export type ImproveState = {
  /** 제안을 받은 점검 id(제안은 그 점검의 조정용 질의만 보고 만든다). */
  checkId: number | null;
  improvements: ImprovementSuggestion[];
  status: Status;
  /** 제안 순번 → 재측정 결과. 새 제안을 받으면 비운다. */
  measures: Record<number, Measure>;
  /** 폼에 반영한 제안 순번. */
  applied: number[];
};

const emptyMeasure = (mode: Measure["mode"]): Measure => ({ status: "running", mode, before: null, after: null, worsened: [], checks: null, progress: null, findingId: null, recordFailed: false, queueFull: false });

/**
 * 4단계 개선: 점검 결과로 진단별 제안을 받고, 지금 초안과 제안을 적용한 초안을 같은 질의 세트로 다시 재 전/후를 보인다.
 * 임베딩 단계로 먼저 재고, 진단이 LLM 단계에 걸리면(LLM 거절 · LLM 없이 판정 불가 행) 임베딩 + LLM 점검 두 개로 다시 잰 뒤
 * 전 · 후 점검 id 와 확인용 지표를 분석 기록으로 남겨 나중에 다시 연다. 확인용 질의에서 나빠지면 표시한다. 자동 저장하지 않는다.
 */
export class ImproveModel extends SliceModel<ImproveState> {
  /** dispose 뒤에는 진행 중인 재측정 구독을 멈춘다. */
  private readonly lifetime = new AbortController();

  constructor(private readonly ctx: StoreContext, private readonly record: (input: RoutingFindingInput) => Promise<RoutingFinding | null> = async () => null) {
    super({ checkId: null, improvements: [], status: "idle", measures: {}, applied: [] });
  }

  async suggest(checkId: number): Promise<void> {
    this.mutate((s) => {
      s.status = "running";
      s.checkId = checkId;
    });
    try {
      const { improvements } = await this.ctx.api.suggest({ mode: "improve", draft: this.ctx.draft(), checkId });
      this.mutate((s) => {
        s.improvements = improvements;
        s.measures = {};
        s.applied = [];
        s.status = "done";
      });
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }

  /** 제안 하나를 재측정한다. repeats 는 LLM 점검의 반복 수(점검 절의 설정을 따른다). */
  async measure(index: number, repeats = 1): Promise<void> {
    const suggestion = this.value.improvements[index];
    if (!suggestion) return;
    this.mutate((s) => void (s.measures[index] = emptyMeasure("embedding")));
    const draft = this.ctx.draft();
    const applied = applyProposal(draft, suggestion.proposal);
    const queries = this.ctx.queryInputs();
    try {
      const [before, after] = await Promise.all([this.ctx.api.embeddingCheck({ draft, queries }), this.ctx.api.embeddingCheck({ draft: applied, queries })]);
      if (!needsLlm(suggestion.diagnosis, [before.rows, after.rows])) {
        this.mutate((s) => void (s.measures[index] = { ...emptyMeasure("embedding"), status: "done", before: before.metrics, after: after.metrics, worsened: verifyWorsened(before.metrics, after.metrics) }));
        return;
      }
      this.mutate((s) => void (s.measures[index] = emptyMeasure("check")));
      const request = (target: typeof draft): RoutingCheckRequest => ({ draft: target, queries, stages: ["embedding", "llm"], repeats, compareBaseline: false });
      const [startBefore, startAfter] = await Promise.all([this.ctx.api.startCheck(request(draft)), this.ctx.api.startCheck(request(applied))]);
      const latest: Record<"before" | "after", RoutingCheck> = { before: startBefore, after: startAfter };
      const progress = () =>
        this.mutate((s) => {
          const m = s.measures[index];
          if (!m) return;
          m.checks = { before: latest.before.id, after: latest.after.id };
          m.progress = { done: latest.before.progress.done + latest.after.progress.done, total: latest.before.progress.total + latest.after.progress.total };
        });
      progress();
      const { signal } = this.lifetime;
      const [doneBefore, doneAfter] = await Promise.all([
        waitForCheck(this.ctx, startBefore, signal, (check) => ((latest.before = check), progress())),
        waitForCheck(this.ctx, startAfter, signal, (check) => ((latest.after = check), progress()))
      ]);
      if (doneBefore.status !== "done" || doneAfter.status !== "done" || !doneBefore.result || !doneAfter.result) throw new Error("check not done");
      const worsened = verifyWorsened(doneBefore.result.metrics, doneAfter.result.metrics);
      this.mutate((s) => void Object.assign(s.measures[index], { status: "done", before: doneBefore.result!.metrics, after: doneAfter.result!.metrics, worsened }));
      if (draft.id === null) return;
      const finding = await this.record(
        measureInput(draft.id, {
          diagnosis: suggestion.diagnosis, sourceCheckId: this.value.checkId, beforeCheckId: doneBefore.id, afterCheckId: doneAfter.id, stages: ["embedding", "llm"],
          verify: { before: doneBefore.result.metrics.verify, after: doneAfter.result.metrics.verify }, worsened, proposal: suggestion.proposal
        }, measureAuthor)
      );
      this.mutate((s) => void Object.assign(s.measures[index], finding ? { findingId: finding.id } : { recordFailed: true }));
    } catch (error) {
      this.mutate((s) => void Object.assign(s.measures[index] ?? (s.measures[index] = emptyMeasure("embedding")), { status: "failed", queueFull: isQueueFull(error) }));
    }
  }

  markApplied(index: number): void {
    if (!this.value.applied.includes(index)) this.mutate((s) => void s.applied.push(index));
  }

  dispose(): void {
    this.lifetime.abort();
  }
}
