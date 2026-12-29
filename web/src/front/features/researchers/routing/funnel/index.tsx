import { useEffect } from "react";
import { maxCheckRepeats, type RoutingCheckStage, type RoutingCheckStatus } from "dualcontext_domain/common";
import { TokenBadges } from "../../../../components/token-usage/badge";
import { Button } from "../../../../components/ui/button";
import { Checkbox, Input, Select } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { isTerminal, staleReason } from "../store/model";
import { MetricsView } from "./metrics/index";
import { progressPercent } from "./model";
import { RSC } from "./resource";
import { FunnelTable } from "./table/index";

const stageText: Record<RoutingCheckStage, RSC> = {
  embedding: RSC.RESEARCHERS_ROUTING_FUNNEL_STAGE_EMBEDDING_TEXT,
  llm: RSC.RESEARCHERS_ROUTING_FUNNEL_STAGE_LLM_TEXT,
  collect: RSC.RESEARCHERS_ROUTING_FUNNEL_STAGE_COLLECT_TEXT
};
export const checkStatusText: Record<RoutingCheckStatus, RSC> = {
  queued: RSC.RESEARCHERS_ROUTING_FUNNEL_STATUS_QUEUED_STATUS,
  running: RSC.RESEARCHERS_ROUTING_FUNNEL_STATUS_RUNNING_STATUS,
  done: RSC.RESEARCHERS_ROUTING_FUNNEL_STATUS_DONE_STATUS,
  failed: RSC.RESEARCHERS_ROUTING_FUNNEL_STATUS_FAILED_STATUS,
  cancelled: RSC.RESEARCHERS_ROUTING_FUNNEL_STATUS_CANCELLED_STATUS
};

/**
 * 3단계 점검 작업: 단계(LLM · 수집) · 반복 수 · 기준 비교를 고르고, 예상 호출 수를 확인한 뒤 시작한다. 진행률 · 취소, 기록 목록,
 * 설정이 바뀐 기록의 「오래됨」과 같은 세트 다시 돌리기.
 */
export function CheckSection({ store, t }: { store: RoutingStore; t: Texts }) {
  useEffect(() => store.check.attach(), [store]);
  const check = useModel(store.check).value;
  const draft = useModel(store.draft).value;
  const queryCount = useModel(store.queries).value.items.length;
  const current = check.current;
  const running = current !== null && !isTerminal(current.status);
  const stale = current ? staleReason(current, draft) : null;

  return (
    <Section name="check" title={t[RSC.RESEARCHERS_ROUTING_FUNNEL_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_FUNNEL_HINT_MESSAGE]}>
      <fieldset className="flex flex-wrap items-center gap-4 text-sm">
        <legend className="sr-only">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_STAGES_LABEL]}</legend>
        {(["embedding", "llm", "collect"] as const).map((stage) => (
          <label key={stage} className="flex items-center gap-2">
            <Checkbox data-testid={`routing-check-stage-${stage}`} checked={check.stages.includes(stage)} disabled={stage === "embedding" || running} onChange={() => store.check.toggleStage(stage)} />
            {t[stageText[stage]]}
          </label>
        ))}
        <label className="flex items-center gap-2">
          {t[RSC.RESEARCHERS_ROUTING_FUNNEL_REPEATS_LABEL]}
          <Input data-testid="routing-check-repeats" type="number" min={1} max={maxCheckRepeats} className="w-20" value={check.repeats} disabled={running || !check.stages.includes("llm")} onChange={(e) => store.check.setRepeats(Number(e.target.value))} />
        </label>
        <label className="flex items-center gap-2">
          <Checkbox data-testid="routing-check-baseline" checked={check.compareBaseline} disabled={running} onChange={(e) => store.check.setCompareBaseline(e.target.checked)} />
          {t[RSC.RESEARCHERS_ROUTING_FUNNEL_BASELINE_LABEL]}
        </label>
      </fieldset>
      {queryCount === 0 && <p role="status" data-testid="routing-check-noqueries" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_NOQUERIES_MESSAGE]}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Button type="button" variant="outline" size="sm" data-testid="routing-check-estimate" disabled={running || queryCount === 0 || check.estimateStatus === "running"} onClick={() => void store.check.loadEstimate()}>
          {t[RSC.RESEARCHERS_ROUTING_FUNNEL_ESTIMATE_BUTTON]}
        </Button>
        {check.estimate && (
          <p role="status" data-testid="routing-check-estimate-result" data-embedding={check.estimate.embeddingCalls} data-chat={check.estimate.chatCalls} className="text-sm">
            {t[RSC.RESEARCHERS_ROUTING_FUNNEL_ESTIMATE_STATUS]}: {t[RSC.RESEARCHERS_ROUTING_FUNNEL_ESTIMATE_EMBEDDING_LABEL]} <span className="font-mono">{check.estimate.embeddingCalls}</span> · {t[RSC.RESEARCHERS_ROUTING_FUNNEL_ESTIMATE_CHAT_LABEL]} <span className="font-mono">{check.estimate.chatCalls}</span>
          </p>
        )}
        <Button type="button" size="sm" data-testid="routing-check-start" disabled={running || check.estimate === null} onClick={() => void store.check.start()}>
          {t[RSC.RESEARCHERS_ROUTING_FUNNEL_START_BUTTON]}
        </Button>
        {running && (
          <Button type="button" variant="outline" size="sm" data-testid="routing-check-cancel" onClick={() => void store.check.cancel()}>
            {t[RSC.RESEARCHERS_ROUTING_FUNNEL_CANCEL_BUTTON]}
          </Button>
        )}
      </div>
      <StatusLine status={check.estimateStatus === "failed" ? "failed" : check.status === "failed" ? "failed" : "idle"} testId="routing-check" t={t} />
      {check.queueFull && <p role="alert" data-testid="routing-check-queue-full" className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_QUEUEFULL_ALERT]}</p>}
      {current && (
        <div className="grid gap-2" data-testid="routing-check-current" data-status={current.status} data-check-id={current.id}>
          <p role="status" className="text-sm">{t[checkStatusText[current.status]]}{current.error ? ` · ${current.error}` : ""}</p>
          {running && (
            <div className="grid gap-1">
              <progress data-testid="routing-check-progress" aria-label={t[RSC.RESEARCHERS_ROUTING_FUNNEL_PROGRESS_LABEL]} max={100} value={progressPercent(current)} className="w-full max-w-md" />
              <span className="font-mono text-sm text-muted">{current.progress.done}/{current.progress.total}</span>
            </div>
          )}
          {stale && (
            <div className="flex flex-wrap items-center gap-2">
              <p role="alert" data-testid="routing-check-stale" data-reason={stale} className="text-sm text-danger">
                {stale === "server" ? t[RSC.RESEARCHERS_ROUTING_FUNNEL_STALE_SERVER_ALERT] : t[RSC.RESEARCHERS_ROUTING_FUNNEL_STALE_DRAFT_ALERT]}
              </p>
              {!running && (
                <Button type="button" variant="outline" size="sm" data-testid="routing-check-rerun" onClick={() => void store.check.rerun(current.id)}>
                  {t[RSC.RESEARCHERS_ROUTING_FUNNEL_RERUN_BUTTON]}
                </Button>
              )}
            </div>
          )}
          <details className="text-sm text-muted">
            <summary className="cursor-pointer">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_SNAPSHOT_LABEL]}</summary>
            <dl className="mt-1 grid gap-0.5">
              <div><dt className="inline">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_MODELS_LABEL]}: </dt><dd className="inline font-mono">{current.snapshot.embeddingModel} · {current.snapshot.chatModel}</dd></div>
              <div><dt className="inline">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_STAGES_LABEL]}: </dt><dd className="inline">{current.snapshot.group.name} · {current.snapshot.router.name} · {current.snapshot.stages.map((stage) => t[stageText[stage]]).join(", ")} · {current.snapshot.repeats}</dd></div>
              <div><dt className="inline">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COMPARED_LABEL]}: </dt><dd className="inline">{current.snapshot.compared.join(", ") || "-"}</dd></div>
            </dl>
          </details>
          {current.result && (
            <>
              {current.result.usage && (
                <p className="text-sm">
                  <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_USAGE_LABEL]}: </span>
                  <TokenBadges entries={current.result.usage.entries} requests={current.result.usage.requests} testId="routing-check-usage" t={t} />
                </p>
              )}
              <MetricsView result={current.result} testId="routing-check-metrics" t={t} />
              <FunnelTable rows={current.result.rows} testId="routing-check-table" t={t} />
            </>
          )}
        </div>
      )}
      {check.history.length > 1 && (
        <label className="flex max-w-md items-center gap-2 text-sm text-muted">
          {t[RSC.RESEARCHERS_ROUTING_FUNNEL_HISTORY_LABEL]}
          <Select data-testid="routing-check-history" value={current ? String(current.id) : ""} onChange={(e) => store.check.select(Number(e.target.value))}>
            {check.history.map((entry) => (
              <option key={entry.id} value={String(entry.id)}>#{entry.id} · {entry.createdAt.slice(0, 16).replace("T", " ")} · {t[checkStatusText[entry.status]]}</option>
            ))}
          </Select>
        </label>
      )}
    </Section>
  );
}
