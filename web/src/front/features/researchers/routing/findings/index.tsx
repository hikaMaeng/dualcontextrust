import { useState } from "react";
import type { FindingStatus, FindingTargetKind } from "dualcontext_domain/common";
import { Button } from "../../../../components/ui/button";
import { Select, Textarea } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { countOpen, measureOf, targetOf } from "./model";
import { RSC } from "./resource";

const statusText: Record<FindingStatus, RSC> = {
  open: RSC.RESEARCHERS_ROUTING_FINDINGS_STATUS_OPEN_TEXT,
  applied: RSC.RESEARCHERS_ROUTING_FINDINGS_STATUS_APPLIED_TEXT,
  disproved: RSC.RESEARCHERS_ROUTING_FINDINGS_STATUS_DISPROVED_TEXT
};
const targetText: Record<FindingTargetKind, RSC> = {
  researcher: RSC.RESEARCHERS_ROUTING_FINDINGS_TARGET_RESEARCHER_TEXT,
  group: RSC.RESEARCHERS_ROUTING_FINDINGS_TARGET_GROUP_TEXT,
  router: RSC.RESEARCHERS_ROUTING_FINDINGS_TARGET_ROUTER_TEXT
};
/** 작성 화면에서 올린 기록의 작성 주체(에이전트 세션 · 스크립트는 API 로 자기 이름을 단다). */
export const authorName = "admin-ui";

/**
 * 분석 기록: 이 조사원 · 소속 그룹 · 그룹 라우터의 기록(관측 · 근거 · 상태, 대상 표시). 설명을 자동으로 바꾸지 않는 자료다.
 * 상태(열림 · 반영 · 반증)를 고치고 지울 수 있다. 개선 재측정 기록은 전 · 후 점검을 다시 연다.
 */
export function FindingsSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const { items, targets, status, writeFailed } = useModel(store.findings).value;
  // 새 기록 입력과 대상 선택. 수명: 이 컴포넌트.
  const [observation, setObservation] = useState("");
  const [kind, setKind] = useState<FindingTargetKind | "">("");
  const chosen = kind !== "" && targets.some((target) => target.kind === kind) ? kind : targets[0]?.kind;
  return (
    <Section name="findings" title={t[RSC.RESEARCHERS_ROUTING_FINDINGS_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_FINDINGS_HINT_MESSAGE]}>
      <div className="flex flex-wrap items-center gap-2">
        <Button type="button" variant="outline" size="sm" data-testid="routing-findings-reload" disabled={status === "running"} onClick={() => void store.findings.load()}>{t[RSC.RESEARCHERS_ROUTING_FINDINGS_RELOAD_BUTTON]}</Button>
        {targets.length > 0 && (
          <span data-testid="routing-findings-targets" className="text-sm text-muted">
            {targets.map((target) => `${t[targetText[target.kind]]} ${target.name}`).join(" · ")}
          </span>
        )}
      </div>
      <StatusLine status={status} testId="routing-findings" t={t} />
      {status === "done" && <p data-testid="routing-findings-open" data-open={countOpen(items)} className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_OPEN_LABEL]}: <span className="font-mono">{countOpen(items)}</span></p>}
      {status === "done" && items.length === 0 && <p data-testid="routing-findings-empty" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_EMPTY_MESSAGE]}</p>}
      {items.length > 0 && (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_FINDINGS_LIST_LABEL]} className="grid gap-1">
          {items.map((finding) => {
            const target = targetOf(finding, targets);
            const measure = measureOf(finding);
            return (
              <li key={finding.id} data-testid="routing-finding" data-status={finding.status} data-target-kind={finding.target.kind} data-measure={measure !== null} className="grid gap-1 rounded-md border border-line p-2 text-sm">
                <span data-testid="routing-finding-target" className="text-muted">{t[targetText[finding.target.kind]]} · {target ? target.name : `#${finding.target.id}`}</span>
                <blockquote className="whitespace-pre-wrap">{finding.observation}</blockquote>
                {measure && (
                  <div className="flex flex-wrap items-center gap-2" data-testid="routing-finding-measure" data-before={measure.beforeCheckId} data-after={measure.afterCheckId}>
                    <Button type="button" variant="outline" size="sm" data-testid="routing-finding-open-before" onClick={() => void store.check.open(measure.beforeCheckId)}>{t[RSC.RESEARCHERS_ROUTING_FINDINGS_OPEN_BEFORE_BUTTON]} #{measure.beforeCheckId}</Button>
                    <Button type="button" variant="outline" size="sm" data-testid="routing-finding-open-after" onClick={() => void store.check.open(measure.afterCheckId)}>{t[RSC.RESEARCHERS_ROUTING_FINDINGS_OPEN_AFTER_BUTTON]} #{measure.afterCheckId}</Button>
                    {measure.worsened.length > 0 && <span role="note" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_MEASURE_WORSENED_TEXT]}: {measure.worsened.join(", ")}</span>}
                  </div>
                )}
                <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_AUTHOR_LABEL]}: {finding.author || "-"} · {finding.updatedAt.slice(0, 16).replace("T", " ")}</span>
                {(finding.evidence.runIds.length > 0 || finding.evidence.reports.length > 0 || finding.evidence.queries.length > 0) && (
                  <details>
                    <summary className="cursor-pointer text-muted">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_EVIDENCE_LABEL]}</summary>
                    <ul className="mt-1 grid gap-0.5 font-mono text-muted">
                      {finding.evidence.runIds.map((id) => <li key={`run-${id}`}>#{id}</li>)}
                      {finding.evidence.reports.map((report) => <li key={`report-${report}`}>{report}</li>)}
                      {finding.evidence.queries.map((query, index) => <li key={`query-${index}`} className="font-sans">{query}</li>)}
                    </ul>
                  </details>
                )}
                <div className="flex flex-wrap items-center gap-2">
                  <label className="flex items-center gap-2 text-muted">
                    {t[RSC.RESEARCHERS_ROUTING_FINDINGS_STATUS_LABEL]}
                    <Select data-testid="routing-finding-status" className="w-auto" value={finding.status} onChange={(e) => void store.findings.setStatus(finding.id, e.target.value as FindingStatus)}>
                      {(Object.keys(statusText) as FindingStatus[]).map((value) => <option key={value} value={value}>{t[statusText[value]]}</option>)}
                    </Select>
                  </label>
                  <Button type="button" variant="outline" size="sm" className="text-danger" data-testid="routing-finding-delete" onClick={() => void store.findings.remove(finding.id)}>{t[RSC.RESEARCHERS_ROUTING_FINDINGS_DELETE_BUTTON]}</Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {targets.length > 0 && chosen && (
        <>
          <div className="flex flex-wrap items-end gap-2">
            <label className="grid min-w-64 flex-1 gap-1 text-sm text-muted">
              {t[RSC.RESEARCHERS_ROUTING_FINDINGS_NEW_LABEL]}
              <Textarea data-testid="routing-finding-new" className="min-h-16 font-sans" value={observation} onChange={(e) => setObservation(e.target.value)} />
            </label>
            <label className="grid gap-1 text-sm text-muted">
              {t[RSC.RESEARCHERS_ROUTING_FINDINGS_TARGET_LABEL]}
              <Select data-testid="routing-finding-target-select" className="w-auto" value={chosen} onChange={(e) => setKind(e.target.value as FindingTargetKind)}>
                {targets.map((target) => <option key={target.kind} value={target.kind}>{t[targetText[target.kind]]} · {target.name}</option>)}
              </Select>
            </label>
          </div>
          <div>
            <Button type="button" variant="outline" size="sm" data-testid="routing-finding-add" disabled={observation.trim() === ""} onClick={() => void store.findings.add(observation, authorName, chosen).then((ok) => ok && setObservation(""))}>
              {t[RSC.RESEARCHERS_ROUTING_FINDINGS_ADD_BUTTON]}
            </Button>
          </div>
        </>
      )}
      {writeFailed && <p role="alert" data-testid="routing-findings-write-failed" className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_FINDINGS_WRITE_FAILED_ALERT]}</p>}
    </Section>
  );
}
