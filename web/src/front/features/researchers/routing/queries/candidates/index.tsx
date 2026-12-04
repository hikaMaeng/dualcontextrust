import { useState } from "react";
import type { RoutingQueryCandidate, RoutingQueryPurpose } from "dualcontext_domain/common";
import { Button } from "../../../../../components/ui/button";
import { Select } from "../../../../../components/ui/input";
import type { Texts } from "../../../../../i18n";
import { useModel } from "../../kit/use-model";
import { RSC as CARD } from "../../resource";
import { StatusLine, purposeText } from "../../section/index";
import type { QueriesModel } from "../store";
import { RSC } from "../resource";

const reasonText: Record<RoutingQueryCandidate["reason"], RSC> = {
  "no-researcher": RSC.RESEARCHERS_ROUTING_QUERIES_REASON_NO_RESEARCHER_TEXT,
  "no-material": RSC.RESEARCHERS_ROUTING_QUERIES_REASON_NO_MATERIAL_TEXT,
  "near-threshold": RSC.RESEARCHERS_ROUTING_QUERIES_REASON_NEAR_THRESHOLD_TEXT
};

/** 실행 로그의 질의 후보(조사원 0개 · 자료 0개 · 기준값 근처). 작성자가 「골랐어야 함 / 말았어야 함」 라벨을 달면 실제 질의가 된다. */
export function CandidatesView({ queries, t }: { queries: QueriesModel; t: Texts }) {
  const state = useModel(queries).value;
  // 라벨을 달 때 쓸 목적. 수명: 이 컴포넌트(화면 선택값).
  const [purpose, setPurpose] = useState<RoutingQueryPurpose>("tune");
  return (
    <div role="group" aria-labelledby="routing-candidates-heading" data-testid="routing-candidates" className="grid gap-2">
      <h4 id="routing-candidates-heading" className="text-sm font-semibold text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_CANDIDATES_HEADING_TEXT]}</h4>
      <div className="flex flex-wrap items-center gap-2">
        <Button type="button" variant="outline" size="sm" data-testid="routing-candidates-load" disabled={state.candidatesStatus === "running"} onClick={() => void queries.loadCandidates()}>
          {t[RSC.RESEARCHERS_ROUTING_QUERIES_CANDIDATES_BUTTON]}
        </Button>
        <label className="flex items-center gap-1 text-sm text-muted">
          {t[CARD.RESEARCHERS_ROUTING_PURPOSE_LABEL]}
          <Select data-testid="routing-candidates-purpose" className="w-auto" value={purpose} onChange={(e) => setPurpose(e.target.value as RoutingQueryPurpose)}>
            {(["tune", "verify"] as const).map((value) => <option key={value} value={value}>{t[purposeText[value]]}</option>)}
          </Select>
        </label>
      </div>
      <StatusLine status={state.candidatesStatus} testId="routing-candidates" t={t} />
      {state.candidatesStatus === "done" && state.candidates.length === 0 && <p className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_CANDIDATES_EMPTY_MESSAGE]}</p>}
      {state.candidates.length > 0 && (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_QUERIES_CANDIDATES_HEADING_TEXT]} className="grid gap-1">
          {state.candidates.map((candidate) => (
            <li key={`${candidate.runId}-${candidate.query}`} data-testid="routing-candidate" data-reason={candidate.reason} data-run-id={candidate.runId} className="grid gap-1 rounded-md border border-line p-2 text-sm">
              <span>{candidate.query}</span>
              <span className="text-muted">
                {t[reasonText[candidate.reason]]}
                {candidate.score !== undefined && <span className="font-mono"> · {candidate.score.toFixed(3)}{candidate.threshold !== undefined ? ` / ${candidate.threshold}` : ""}</span>}
                {" · "}{t[RSC.RESEARCHERS_ROUTING_QUERIES_RUN_LABEL]} #{candidate.runId}
                {candidate.planItem && <> · {t[RSC.RESEARCHERS_ROUTING_QUERIES_PLANITEM_TEXT]}</>}
                {candidate.selected.length > 0 && <> · {candidate.selected.join(", ")}</>}
              </span>
              <div className="flex flex-wrap gap-2">
                <Button type="button" variant="outline" size="sm" data-testid="routing-candidate-select" onClick={() => void queries.labelCandidate(candidate, "select", purpose)}>{t[RSC.RESEARCHERS_ROUTING_QUERIES_LABEL_SELECT_BUTTON]}</Button>
                <Button type="button" variant="outline" size="sm" data-testid="routing-candidate-avoid" onClick={() => void queries.labelCandidate(candidate, "avoid", purpose)}>{t[RSC.RESEARCHERS_ROUTING_QUERIES_LABEL_AVOID_BUTTON]}</Button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
