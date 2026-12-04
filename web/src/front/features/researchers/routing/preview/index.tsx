import type { KeyboardEvent } from "react";
import { Button } from "../../../../components/ui/button";
import { Input } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { formatScore } from "../funnel/model";
import { DropReason } from "../funnel/table/index";
import { useModel } from "../kit/use-model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { draftVerdicts, orderLanes } from "./model";
import { RSC } from "./resource";

/**
 * 단일 질의 미리보기: 질의 하나로 저장하지 않은 초안을 넣은 실제 라우팅을 돌려(POST /router/preview 의 draft) 질의 · 하위 질문별,
 * 그룹(갈래)별 후보 점수 · 순위 · 통과/탈락 이유를 보인다. 수집 · 프로시저 라우팅은 하지 않는다.
 */
export function PreviewSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const { query, result, status } = useModel(store.preview).value;
  const lanes = result ? orderLanes(result.candidates ?? []) : [];
  const verdicts = draftVerdicts(lanes);
  // 카드는 조사원 폼 안에 있다. Enter 가 폼 저장으로 가지 않게 미리보기 실행으로 바꾼다.
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    void store.preview.run();
  };
  return (
    <Section name="preview" title={t[RSC.RESEARCHERS_ROUTING_PREVIEW_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_PREVIEW_HINT_MESSAGE]}>
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid min-w-64 flex-1 gap-1 text-sm text-muted">
          {t[RSC.RESEARCHERS_ROUTING_PREVIEW_QUERY_LABEL]}
          <Input data-testid="routing-preview-query" value={query} onChange={(e) => store.preview.setQuery(e.target.value)} onKeyDown={onKey} />
        </label>
        <Button type="button" size="sm" data-testid="routing-preview-run" disabled={query.trim() === "" || status === "running"} onClick={() => void store.preview.run()}>
          {t[RSC.RESEARCHERS_ROUTING_PREVIEW_RUN_BUTTON]}
        </Button>
      </div>
      <StatusLine status={status} testId="routing-preview" t={t} />
      {result && (
        <div data-testid="routing-preview-result" className="grid gap-2 text-sm">
          <p>
            <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_SELECTED_LABEL]}: </span>
            <span data-testid="routing-preview-selected">{result.selected.length > 0 ? result.selected.join(", ") : t[RSC.RESEARCHERS_ROUTING_PREVIEW_NONE_MESSAGE]}</span>
            <span className="text-muted"> · {result.mode} · <span className="font-mono">{result.ms}</span>ms</span>
          </p>
          {verdicts.length === 0 && <p role="note" data-testid="routing-preview-notcandidate" className="text-muted">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_NOTCANDIDATE_MESSAGE]}</p>}
          {lanes.length > 0 && (
            <div className="overflow-x-auto">
              <table data-testid="routing-preview-table" aria-label={t[RSC.RESEARCHERS_ROUTING_PREVIEW_TABLE_LABEL]} className="w-full min-w-[36rem] text-left">
                <thead className="text-muted">
                  <tr>
                    <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_COL_ASKED_TEXT]}</th>
                    <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_COL_NAME_TEXT]}</th>
                    <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_COL_SCORE_TEXT]}</th>
                    <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_PREVIEW_COL_RESULT_TEXT]}</th>
                  </tr>
                </thead>
                <tbody>
                  {lanes.flatMap((lane, li) =>
                    lane.items.map((item, ii) => (
                      <tr key={`${li}-${ii}`} data-testid="routing-preview-candidate" data-draft={item.draft} data-passed={item.passed} className={`border-t border-line align-top ${item.draft ? "font-semibold" : ""}`}>
                        <td className="p-1 text-muted">{ii === 0 ? `${lane.asked} · ${lane.group}` : ""}</td>
                        <td className="p-1">{item.name}{item.draft && <span className="ms-1 text-accent">({t[RSC.RESEARCHERS_ROUTING_PREVIEW_DRAFT_TEXT]})</span>}</td>
                        <td className="p-1 font-mono">{formatScore(item.score)}{item.rank !== null ? ` #${item.rank}` : ""}</td>
                        <td className={item.passed ? "p-1" : "p-1 text-muted"}>{item.passed ? t[RSC.RESEARCHERS_ROUTING_PREVIEW_PASSED_TEXT] : item.reason ? <DropReason reason={item.reason} t={t} /> : "-"}</td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
    </Section>
  );
}
