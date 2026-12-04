import { runNodeKey, type AssessReason, type ItemAssessment, type PlanItem } from "dualcontext_domain/common";
import type { Texts } from "../../../../../../../i18n";
import { cn } from "../../../../../../../lib/utils";
import { itemName } from "../../../model/items";
import { NodeLink } from "../node-link";
import { Section } from "../section";
import { RSC } from "./resource";

type Outcome = (ItemAssessment)["outcome"];

const reasonText: Record<AssessReason, RSC> = {
  covered: RSC.RUNS_ASSESS_REASON_COVERED_TEXT,
  gaps: RSC.RUNS_ASSESS_REASON_GAPS_TEXT,
  "no-needs": RSC.RUNS_ASSESS_REASON_NONEEDS_TEXT,
  "need-unbuilt": RSC.RUNS_ASSESS_REASON_UNBUILT_TEXT,
  "assess-failed": RSC.RUNS_ASSESS_REASON_FAILED_TEXT,
  "no-facts": RSC.RUNS_ASSESS_REASON_NOFACTS_TEXT,
  "too-many-facts": RSC.RUNS_ASSESS_REASON_TOOMANY_TEXT,
  "synthesize-failed": RSC.RUNS_ASSESS_REASON_WRITEFAILED_TEXT,
  reinforced: RSC.RUNS_ASSESS_REASON_REINFORCED_TEXT
};

const outcomeText: Record<Outcome, RSC> = {
  pending: RSC.RUNS_ASSESS_OUTCOME_PENDING_TEXT,
  researched: RSC.RUNS_ASSESS_OUTCOME_RESEARCHED_TEXT,
  synthesized: RSC.RUNS_ASSESS_OUTCOME_SYNTHESIZED_TEXT
};

type Props = { assessment: ItemAssessment; items: PlanItem[]; onSelect: (id: string) => void; t: Texts };

/**
 * 아이템의 빈틈 판정: 판정 · 사유 · 실제 수행, 그리고 필요한 사실마다 근거 유무와 인용 · 근거 아이템.
 * 「조사 생략」은 실제 수행(outcome)이 synthesized 일 때만 보인다(판정이 생략이어도 기록만 모드나 작성 실패면 조사한 것이다).
 */
export function Assessment({ assessment, items, onSelect, t }: Props) {
  return (
    <Section title={t[RSC.RUNS_ASSESS_HEADING_LABEL]} testId="run-node-item-assessment">
      <dl className="grid grid-cols-[max-content_1fr] gap-x-3 gap-y-1" data-decision={assessment.decision} data-reason={assessment.reason} data-outcome={assessment.outcome}>
        <dt className="text-muted">{t[RSC.RUNS_ASSESS_DECISION_LABEL]}</dt>
        <dd data-testid="run-node-item-assessment-decision">{t[assessment.decision === "skip" ? RSC.RUNS_ASSESS_DECISION_SKIP_TEXT : RSC.RUNS_ASSESS_DECISION_RESEARCH_TEXT]}</dd>
        <dt className="text-muted">{t[RSC.RUNS_ASSESS_REASON_LABEL]}</dt>
        <dd data-testid="run-node-item-assessment-reason">{t[reasonText[assessment.reason]]}</dd>
        <dt className="text-muted">{t[RSC.RUNS_ASSESS_OUTCOME_LABEL]}</dt>
        <dd data-testid="run-node-item-assessment-outcome">{t[outcomeText[assessment.outcome]]}</dd>
      </dl>
      <h5 className="text-xs font-semibold text-muted">{t[RSC.RUNS_ASSESS_FACTS_LABEL]}</h5>
      {assessment.facts.length === 0 ? (
        <p className="text-muted">{t[RSC.RUNS_ASSESS_FACTS_NONE_MESSAGE]}</p>
      ) : (
        <ul className="grid gap-2">
          {assessment.facts.map((fact, index) => (
            <li key={index} data-testid="run-node-item-fact" data-quoted={fact.quoted ? "true" : "false"} className="grid gap-1 rounded-md border border-line p-2">
              <p className="flex flex-wrap items-center gap-2">
                <span className={cn("rounded border px-1.5 text-xs", fact.quoted ? "border-accent text-accent" : "border-danger text-danger")}>{t[fact.quoted ? RSC.RUNS_ASSESS_FACT_FOUND_TEXT : RSC.RUNS_ASSESS_FACT_MISSING_TEXT]}</span>
                <span className="text-fg">{fact.fact}</span>
              </p>
              {fact.source !== null && (
                <p className="flex flex-wrap items-center gap-2 text-xs text-muted">
                  {t[RSC.RUNS_ASSESS_SOURCE_LABEL]}: <NodeLink id={runNodeKey.item(fact.source)} name={itemName(items, fact.source)} onSelect={onSelect} />
                </p>
              )}
              {fact.quote !== null && <p className="whitespace-pre-wrap break-words text-xs text-muted">{t[RSC.RUNS_ASSESS_QUOTE_LABEL]}: {fact.quote}</p>}
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}
