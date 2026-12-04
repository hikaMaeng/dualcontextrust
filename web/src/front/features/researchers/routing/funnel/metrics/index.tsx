import type { RoutingCheckMetrics, RoutingCheckResult } from "dualcontext_domain/common";
import type { Texts } from "../../../../../i18n";
import { formatRate, scopesHaveUndecided } from "../model";
import { RSC as CARD } from "../../resource";
import { RSC } from "../resource";

type Scope = keyof Pick<RoutingCheckResult, "metrics">["metrics"];
const scopes: { scope: Scope; text: CARD }[] = [
  { scope: "all", text: CARD.RESEARCHERS_ROUTING_SCOPE_ALL_TEXT },
  { scope: "tune", text: CARD.RESEARCHERS_ROUTING_SCOPE_TUNE_TEXT },
  { scope: "verify", text: CARD.RESEARCHERS_ROUTING_SCOPE_VERIFY_TEXT }
];
const rates: { key: "positiveSelectRate" | "neighborFalseRate" | "unrelatedFalseRate" | "materialReachRate"; text: CARD }[] = [
  { key: "positiveSelectRate", text: CARD.RESEARCHERS_ROUTING_METRIC_POSITIVE_LABEL },
  { key: "neighborFalseRate", text: CARD.RESEARCHERS_ROUTING_METRIC_NEIGHBOR_LABEL },
  { key: "unrelatedFalseRate", text: CARD.RESEARCHERS_ROUTING_METRIC_UNRELATED_LABEL },
  { key: "materialReachRate", text: CARD.RESEARCHERS_ROUTING_METRIC_MATERIAL_LABEL }
];

function Cell({ now, before }: { now: string; before: string | null }) {
  return <td className="p-1 font-mono">{now}{before !== null && before !== now && <span className="ms-1 text-muted">({before})</span>}</td>;
}

/**
 * 지표 표: 전체 · 조정용 · 확인용별 양성 선택률, 이웃 · 무관 오선택률, 자료 도달률, 다른 조사원이 잃은 질의 수.
 * 판정 불가 행이 있으면(result.undecided) 머리에 LLM 단계 점검을 권하고, 지표마다 분모에서 뺀 수(metrics.*.undecided)를 보인다.
 * baseline(초안 없이 같은 세트)이 있으면 괄호로 함께 보인다. 양성 질의가 생성 질의뿐이면 「생성 질의 기준」을 알린다.
 */
export function MetricsView({ result, testId, t }: { result: RoutingCheckResult; testId: string; t: Texts }) {
  const { metrics, baseline } = result;
  const stolen = metrics.all.stolen;
  // 판정 불가로 분모에서 뺀 질의(서버 지표의 undecided). 하나라도 있으면 지표 표에 「판정 불가 N건 제외」 줄을 둔다.
  const hasUndecided = scopesHaveUndecided(metrics);
  const row = (label: string, pick: (m: RoutingCheckMetrics) => string, key: string) => (
    <tr key={key} data-metric={key} className="border-t border-line">
      <th scope="row" className="p-1 text-start font-normal text-muted">{label}</th>
      {scopes.map(({ scope }) => <Cell key={scope} now={pick(metrics[scope])} before={baseline ? pick(baseline[scope]) : null} />)}
    </tr>
  );
  return (
    <div className="grid gap-2" data-testid={testId}>
      {result.undecided === "llm-required" && (
        <p role="alert" data-testid={`${testId}-undecided`} className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_UNDECIDED_HEAD_ALERT]}</p>
      )}
      {metrics.all.generatedOnly && <p role="note" data-testid={`${testId}-generated-only`} className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_GENERATEDONLY_ALERT]}</p>}
      <div className="overflow-x-auto">
        <table aria-label={t[RSC.RESEARCHERS_ROUTING_FUNNEL_METRICS_LABEL]} className="text-sm">
          <thead className="text-muted">
            <tr>
              <th scope="col" className="p-1" />
              {scopes.map(({ scope, text }) => <th key={scope} scope="col" className="p-1 text-start">{t[text]}</th>)}
            </tr>
          </thead>
          <tbody>
            {row(t[CARD.RESEARCHERS_ROUTING_METRIC_QUERIES_LABEL], (m) => String(m.queries), "queries")}
            {rates.map(({ key, text }) => row(t[text], (m) => formatRate(m[key]), key))}
            {row(t[CARD.RESEARCHERS_ROUTING_METRIC_STOLEN_LABEL], (m) => String(m.stolen.length), "stolen")}
            {hasUndecided && row(t[RSC.RESEARCHERS_ROUTING_FUNNEL_UNDECIDED_COUNT_ALERT], (m) => String(m.undecided ?? 0), "undecided")}
          </tbody>
        </table>
      </div>
      {baseline && <p className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_BASELINE_TEXT]}</p>}
      {stolen.length > 0 && (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_FUNNEL_STOLEN_LABEL]} data-testid={`${testId}-stolen`} className="grid gap-0.5 text-sm">
          {stolen.map((entry, index) => <li key={`${entry.from}-${index}`}><span className="text-muted">{entry.from}</span> · {entry.query}</li>)}
        </ul>
      )}
    </div>
  );
}
