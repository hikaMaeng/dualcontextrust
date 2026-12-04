import { useState } from "react";
import type { EmbeddingDropReason, RoutingCheckRow, RoutingFunnel } from "dualcontext_domain/common";
import { Select } from "../../../../../components/ui/input";
import type { Texts } from "../../../../../i18n";
import { expectText, purposeText } from "../../section/index";
import { collectFigures, embeddingFigures, filterRows, formatScore, gapToTop, isUndecided, llmFigures, rowKey, subQuestions, type RowFilter } from "../model";
import { RSC } from "../resource";

const reasonText: Record<EmbeddingDropReason, RSC> = {
  "below-min-score": RSC.RESEARCHERS_ROUTING_FUNNEL_REASON_BELOW_MIN_SCORE_TEXT,
  margin: RSC.RESEARCHERS_ROUTING_FUNNEL_REASON_MARGIN_TEXT,
  "top-k": RSC.RESEARCHERS_ROUTING_FUNNEL_REASON_TOP_K_TEXT,
  "not-candidate": RSC.RESEARCHERS_ROUTING_FUNNEL_REASON_NOT_CANDIDATE_TEXT,
  "individual-router": RSC.RESEARCHERS_ROUTING_FUNNEL_REASON_INDIVIDUAL_ROUTER_TEXT
};
const filters: { value: RowFilter; text: RSC | "tune" | "verify" }[] = [
  { value: "all", text: RSC.RESEARCHERS_ROUTING_FUNNEL_FILTER_ALL_TEXT },
  { value: "wrong", text: RSC.RESEARCHERS_ROUTING_FUNNEL_FILTER_WRONG_TEXT },
  { value: "split", text: RSC.RESEARCHERS_ROUTING_FUNNEL_FILTER_SPLIT_TEXT },
  { value: "undecided", text: RSC.RESEARCHERS_ROUTING_FUNNEL_FILTER_UNDECIDED_TEXT },
  { value: "tune", text: "tune" },
  { value: "verify", text: "verify" }
];

/** 임베딩 탈락 이유 글(단일 질의 미리보기도 같은 문구를 쓴다). 모르는 이유는 그대로 보인다. */
export function DropReason({ reason, t }: { reason: string; t: Texts }) {
  return <>{reason in reasonText ? t[reasonText[reason as EmbeddingDropReason]] : reason}</>;
}

function EmbeddingCell({ embedding, t }: { embedding: RoutingFunnel["embedding"]; t: Texts }) {
  if (!embedding) return <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_NOTRUN_TEXT]}</span>;
  const gap = gapToTop(embedding);
  return (
    <div className="grid gap-0.5" data-passed={embedding.passed} data-reason={embedding.reason ?? ""}>
      <span className="font-mono">{embeddingFigures(embedding)}</span>
      <span className={embedding.passed ? "text-fg" : "text-danger"}>{embedding.passed ? t[RSC.RESEARCHERS_ROUTING_FUNNEL_PASSED_TEXT] : embedding.reason ? t[reasonText[embedding.reason]] : "-"}</span>
      {gap !== null && gap > 0 && <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_GAP_LABEL]}: <span className="font-mono">{gap}</span></span>}
      {embedding.competitors.length > 0 && (
        <span className="text-muted">{embedding.competitors.map((c) => `${c.name} ${c.score.toFixed(3)}`).join(", ")}</span>
      )}
    </div>
  );
}

/**
 * 깔때기 표: 질의마다 후보 → 임베딩(점수 · 순위 · 기준값 · 마진 · topK 중 탈락 이유) → LLM(선택/반복, 갈림) → 수집(자료 수 · 최고 점수).
 * 임베딩 자동 재계산과 점검 작업이 같은 표를 쓴다. LLM 없이 판정할 수 없는 행(undecided)은 「LLM 단계 필요」로 보이고 틀림으로 세지 않는다.
 */
export function FunnelTable({ rows, testId, t }: { rows: RoutingCheckRow[]; testId: string; t: Texts }) {
  const [filter, setFilter] = useState<RowFilter>("all");
  const shown = filterRows(rows, filter);
  return (
    <div className="grid gap-2">
      <label className="flex max-w-xs items-center gap-2 text-sm text-muted">
        {t[RSC.RESEARCHERS_ROUTING_FUNNEL_FILTER_LABEL]}
        <Select data-testid={`${testId}-filter`} value={filter} onChange={(e) => setFilter(e.target.value as RowFilter)}>
          {filters.map((entry) => (
            <option key={entry.value} value={entry.value}>{entry.text === "tune" || entry.text === "verify" ? t[purposeText[entry.text]] : t[entry.text]}</option>
          ))}
        </Select>
      </label>
      <div className="overflow-x-auto">
        <table data-testid={testId} aria-label={t[RSC.RESEARCHERS_ROUTING_FUNNEL_TABLE_LABEL]} className="w-full min-w-[48rem] text-left text-sm">
          <thead className="text-muted">
            <tr>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_QUERY_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_EXPECT_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_EMBEDDING_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_LLM_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_COLLECT_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_RESULT_TEXT]}</th>
              <th scope="col" className="p-1">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_COL_OTHERS_TEXT]}</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((row, index) => (
              <tr key={rowKey(row, index)} data-testid={`${testId}-row`} data-undecided={isUndecided(row)} data-correct={row.correct} data-selected={row.selected && !isUndecided(row)} data-purpose={row.query.purpose} className="border-t border-line align-top">
                <td className="p-1">
                  <span className="block">{row.query.text}</span>
                  <span className="text-muted">{row.group} · {row.router} · {row.funnel.candidates}</span>
                  {row.funnel.partsSkipped === "llm-split" && (
                    <span role="note" data-testid={`${testId}-parts-skipped`} className="mt-1 block text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_PARTS_SKIPPED_MESSAGE]}</span>
                  )}
                  {subQuestions(row).length > 0 && (
                    <details data-testid={`${testId}-parts`} className="mt-1">
                      <summary className="cursor-pointer text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_PARTS_LABEL]} ({subQuestions(row).filter((part) => part.selected).length}/{subQuestions(row).length})</summary>
                      <ul aria-label={t[RSC.RESEARCHERS_ROUTING_FUNNEL_PARTS_LABEL]} className="mt-1 grid gap-1">
                        {subQuestions(row).map((part, pi) => (
                          <li key={pi} data-testid={`${testId}-part`} data-selected={part.selected} data-passed={part.embedding?.passed ?? ""} className="grid gap-0.5">
                            <span>{part.asked}</span>
                            <span className="text-muted">
                              <span className={part.selected ? "text-fg" : ""}>{part.selected ? t[RSC.RESEARCHERS_ROUTING_FUNNEL_PART_SELECTED_TEXT] : t[RSC.RESEARCHERS_ROUTING_FUNNEL_PART_EXCLUDED_TEXT]}</span>
                              {part.embedding && (
                                <>
                                  {" · "}<span className="font-mono">{formatScore(part.embedding.score)}{part.embedding.rank !== null ? ` #${part.embedding.rank}` : ""}</span>
                                  {" · "}{part.embedding.passed ? t[RSC.RESEARCHERS_ROUTING_FUNNEL_PASSED_TEXT] : part.embedding.reason ? <DropReason reason={part.embedding.reason} t={t} /> : "-"}
                                </>
                              )}
                            </span>
                          </li>
                        ))}
                      </ul>
                    </details>
                  )}
                </td>
                <td className="p-1">{t[expectText[row.query.expect]]} · {t[purposeText[row.query.purpose]]}</td>
                <td className="p-1"><EmbeddingCell embedding={row.funnel.embedding} t={t} /></td>
                <td className="p-1">
                  {row.funnel.llm ? (
                    <span data-split={row.funnel.llm.split} className="font-mono">
                      {llmFigures(row.funnel.llm)}{row.funnel.llm.split && <span className="ms-1 font-sans text-danger">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_SPLIT_TEXT]}</span>}
                    </span>
                  ) : isUndecided(row) ? <span className="text-danger">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_UNDECIDED_TEXT]}</span> : <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_NOTRUN_TEXT]}</span>}
                </td>
                <td className="p-1">
                  {row.funnel.collect ? <span className="font-mono">{collectFigures(row.funnel.collect)}</span> : <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_FUNNEL_NOTRUN_TEXT]}</span>}
                </td>
                {isUndecided(row) ? (
                  <td className="p-1 text-muted" data-testid={`${testId}-undecided`}>{t[RSC.RESEARCHERS_ROUTING_FUNNEL_UNDECIDED_TEXT]}</td>
                ) : (
                  <td className={row.correct ? "p-1" : "p-1 text-danger"}>{row.correct ? t[RSC.RESEARCHERS_ROUTING_FUNNEL_CORRECT_TEXT] : t[RSC.RESEARCHERS_ROUTING_FUNNEL_WRONG_TEXT]}</td>
                )}
                <td className="p-1 text-muted">{row.selectedOthers.join(", ") || "-"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
