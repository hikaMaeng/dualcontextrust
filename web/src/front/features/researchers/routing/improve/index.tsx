import type { ImprovementDiagnosis } from "dualcontext_domain/common";
import { Button } from "../../../../components/ui/button";
import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { RSC as CARD } from "../resource";
import { EvidenceList, Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { compareMetrics, formatMetric, noImprovement, proposalPatch, type DraftPatch, type MetricKey, type MetricsSet } from "./model";
import { RSC } from "./resource";

const diagnosisText: Record<ImprovementDiagnosis, RSC> = {
  "below-min-score": RSC.RESEARCHERS_ROUTING_IMPROVE_DIAG_BELOW_MIN_SCORE_TEXT,
  "margin-or-topk": RSC.RESEARCHERS_ROUTING_IMPROVE_DIAG_MARGIN_OR_TOPK_TEXT,
  "llm-rejected": RSC.RESEARCHERS_ROUTING_IMPROVE_DIAG_LLM_REJECTED_TEXT,
  "false-select": RSC.RESEARCHERS_ROUTING_IMPROVE_DIAG_FALSE_SELECT_TEXT,
  "no-material": RSC.RESEARCHERS_ROUTING_IMPROVE_DIAG_NO_MATERIAL_TEXT
};
const metricText: Record<MetricKey, CARD> = {
  positiveSelectRate: CARD.RESEARCHERS_ROUTING_METRIC_POSITIVE_LABEL,
  neighborFalseRate: CARD.RESEARCHERS_ROUTING_METRIC_NEIGHBOR_LABEL,
  unrelatedFalseRate: CARD.RESEARCHERS_ROUTING_METRIC_UNRELATED_LABEL,
  materialReachRate: CARD.RESEARCHERS_ROUTING_METRIC_MATERIAL_LABEL,
  stolen: CARD.RESEARCHERS_ROUTING_METRIC_STOLEN_LABEL
};
const scopes = [
  { scope: "tune", text: CARD.RESEARCHERS_ROUTING_SCOPE_TUNE_TEXT },
  { scope: "verify", text: CARD.RESEARCHERS_ROUTING_SCOPE_VERIFY_TEXT }
] as const;

/** 전/후 비교 표: 조정용 · 확인용 지표별 전 → 후. 나빠진 칸에 data-change="worse". */
function Compare({ before, after, testId, t }: { before: MetricsSet; after: MetricsSet; testId: string; t: Texts }) {
  return (
    <div className="overflow-x-auto">
      <table data-testid={testId} aria-label={t[RSC.RESEARCHERS_ROUTING_IMPROVE_COMPARE_LABEL]} className="text-sm">
        <thead className="text-muted">
          <tr>
            <th scope="col" className="p-1" />
            {scopes.map(({ scope, text }) => <th key={scope} scope="col" className="p-1 text-start">{t[text]} ({t[RSC.RESEARCHERS_ROUTING_IMPROVE_BEFORE_TEXT]} → {t[RSC.RESEARCHERS_ROUTING_IMPROVE_AFTER_TEXT]})</th>)}
          </tr>
        </thead>
        <tbody>
          {(Object.keys(metricText) as MetricKey[]).map((key) => (
            <tr key={key} className="border-t border-line">
              <th scope="row" className="p-1 text-start font-normal text-muted">{t[metricText[key]]}</th>
              {scopes.map(({ scope }) => {
                const delta = compareMetrics(before[scope], after[scope]).find((entry) => entry.key === key);
                if (!delta) return <td key={scope} className="p-1">-</td>;
                const tone = delta.change === "worse" ? "text-danger" : delta.change === "better" ? "text-fg font-semibold" : "text-muted";
                return (
                  <td key={scope} data-scope={scope} data-metric={key} data-change={delta.change} className={`p-1 font-mono ${tone}`}>
                    {formatMetric(key, delta.before)} → {formatMetric(key, delta.after)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/**
 * 4단계 개선: 최근 끝난 점검의 조정용 질의로 진단별 제안을 받고, 재측정으로 전/후를 본 뒤 받아들인 것만 폼에 반영한다.
 * 재측정은 임베딩 단계로 하고, 진단이 LLM 단계에 걸리면 임베딩 + LLM 점검 두 개(전 · 후)로 다시 재 그 점검 id 쌍을 분석 기록에 남긴다.
 * 확인용 질의에서 나빠진 제안은 경고한다. 라우터 설정 변경은 note 로 제안만 한다.
 */
export function ImproveSection({ store, onApply, t }: { store: RoutingStore; onApply: (patch: DraftPatch) => void; t: Texts }) {
  const state = useModel(store.improve).value;
  const current = useModel(store.check).value.current;
  const draftId = useModel(store.draft).value.id;
  const checkId = current && current.status === "done" ? current.id : null;
  return (
    <Section name="improve" title={t[RSC.RESEARCHERS_ROUTING_IMPROVE_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_IMPROVE_HINT_MESSAGE]}>
      <div className="flex flex-wrap items-center gap-2">
        <Button type="button" variant="outline" size="sm" data-testid="routing-improve-suggest" disabled={checkId === null || state.status === "running"} onClick={() => checkId !== null && void store.improve.suggest(checkId)}>
          {t[RSC.RESEARCHERS_ROUTING_IMPROVE_SUGGEST_BUTTON]}
        </Button>
        {checkId === null && <span className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_NOCHECK_MESSAGE]}</span>}
      </div>
      <StatusLine status={state.status} testId="routing-improve" t={t} />
      {state.status === "done" && state.improvements.length === 0 && <p data-testid="routing-improve-empty" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_EMPTY_MESSAGE]}</p>}
      {state.improvements.length > 0 && (
        <ol aria-label={t[RSC.RESEARCHERS_ROUTING_IMPROVE_LIST_LABEL]} className="grid gap-2">
          {state.improvements.map((suggestion, index) => {
            const patch = proposalPatch(suggestion.proposal);
            const measure = state.measures[index];
            return (
              <li key={index} data-testid="routing-improvement" data-diagnosis={suggestion.diagnosis} data-applied={state.applied.includes(index)} className="grid gap-1 rounded-md border border-line p-2 text-sm">
                <p className="font-semibold">{t[diagnosisText[suggestion.diagnosis]]}</p>
                {suggestion.queries.length > 0 && (
                  <details>
                    <summary className="cursor-pointer text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_QUERIES_LABEL]} ({suggestion.queries.length})</summary>
                    <ul className="mt-1 grid gap-0.5">{suggestion.queries.map((query, qi) => <li key={qi}>{query}</li>)}</ul>
                  </details>
                )}
                {suggestion.proposal.description !== undefined && <p data-testid="routing-improvement-description">{suggestion.proposal.description}</p>}
                {suggestion.proposal.keywords !== undefined && <p className="font-mono text-muted">{suggestion.proposal.keywords.join(", ")}</p>}
                {suggestion.proposal.routing && <p className="font-mono text-muted">{JSON.stringify(suggestion.proposal.routing)}</p>}
                {suggestion.proposal.note && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_NOTE_LABEL]}: </span>{suggestion.proposal.note}</p>}
                {suggestion.dataConflict && (
                  <p role="alert" data-testid="routing-improvement-data-conflict" data-terms={suggestion.dataConflict.terms.join(",")} className="text-danger">
                    {t[RSC.RESEARCHERS_ROUTING_IMPROVE_DATACONFLICT_ALERT]}: {suggestion.dataConflict.terms.join(", ")}
                  </p>
                )}
                <EvidenceList evidence={suggestion.evidence} testId="routing-improvement-evidence" t={t} />
                {patch && (
                  <div className="flex flex-wrap items-center gap-2">
                    <Button type="button" variant="outline" size="sm" data-testid="routing-improvement-measure" disabled={measure?.status === "running"} onClick={() => void store.improve.measure(index, store.check.value.repeats)}>
                      {t[RSC.RESEARCHERS_ROUTING_IMPROVE_MEASURE_BUTTON]}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      data-testid="routing-improvement-apply"
                      onClick={() => {
                        onApply(patch);
                        store.improve.markApplied(index);
                      }}
                    >
                      {t[RSC.RESEARCHERS_ROUTING_IMPROVE_APPLY_BUTTON]}
                    </Button>
                    {state.applied.includes(index) && <span role="status" className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_APPLIED_STATUS]}</span>}
                  </div>
                )}
                {measure && (measure.queueFull ? <p role="alert" data-testid="routing-improvement-queue-full" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_QUEUEFULL_ALERT]}</p> : <StatusLine status={measure.status} testId="routing-improvement-measure" t={t} />)}
                {measure?.mode === "check" && (
                  <div className="flex flex-wrap items-center gap-2" data-testid="routing-improvement-checks" data-before={measure.checks?.before ?? ""} data-after={measure.checks?.after ?? ""}>
                    <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_MEASURE_CHECK_MESSAGE]}</span>
                    {measure.progress && measure.status === "running" && (
                      <progress data-testid="routing-improvement-progress" aria-label={t[RSC.RESEARCHERS_ROUTING_IMPROVE_PROGRESS_LABEL]} max={Math.max(1, measure.progress.total)} value={measure.progress.done} className="w-40" />
                    )}
                    {measure.checks && (
                      <>
                        <Button type="button" variant="outline" size="sm" data-testid="routing-improvement-open-before" onClick={() => void store.check.open(measure.checks!.before)}>{t[RSC.RESEARCHERS_ROUTING_IMPROVE_OPEN_BEFORE_BUTTON]} #{measure.checks.before}</Button>
                        <Button type="button" variant="outline" size="sm" data-testid="routing-improvement-open-after" onClick={() => void store.check.open(measure.checks!.after)}>{t[RSC.RESEARCHERS_ROUTING_IMPROVE_OPEN_AFTER_BUTTON]} #{measure.checks.after}</Button>
                      </>
                    )}
                    {measure.findingId !== null && <span role="status" data-testid="routing-improvement-recorded" data-finding-id={measure.findingId} className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_RECORDED_STATUS]}</span>}
                    {measure.recordFailed && <span role="alert" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_RECORD_FAILED_ALERT]}</span>}
                    {measure.status === "done" && draftId === null && <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_UNRECORDED_MESSAGE]}</span>}
                  </div>
                )}
                {measure?.before && measure.after && (
                  <>
                    <Compare before={measure.before} after={measure.after} testId="routing-improvement-compare" t={t} />
                    {measure.mode === "embedding" && <p className="text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_MEASURE_NOTE_MESSAGE]}</p>}
                    {measure.status === "done" && noImprovement(measure.before, measure.after) && (
                      <p role="status" data-testid="routing-improvement-none" className="font-semibold text-muted">{t[RSC.RESEARCHERS_ROUTING_IMPROVE_NONE_STATUS]}</p>
                    )}
                    {measure.worsened.length > 0 && (
                      <p role="alert" data-testid="routing-improvement-worsened" data-metrics={measure.worsened.join(",")} className="text-danger">
                        {t[RSC.RESEARCHERS_ROUTING_IMPROVE_WORSENED_ALERT]}: {measure.worsened.map((key) => t[metricText[key]]).join(", ")}
                      </p>
                    )}
                  </>
                )}
              </li>
            );
          })}
        </ol>
      )}
    </Section>
  );
}
