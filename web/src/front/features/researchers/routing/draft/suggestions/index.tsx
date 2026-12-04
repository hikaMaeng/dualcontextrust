import type { DraftSuggestion } from "dualcontext_domain/common";
import { Button } from "../../../../../components/ui/button";
import type { Texts } from "../../../../../i18n";
import { EvidenceList } from "../../section/index";
import { hasEvidence, keywordDiff, suggestionPatch, type ApplyPart, type DraftPatch } from "../model";
import { RSC } from "../resource";

type Props = {
  suggestions: DraftSuggestion[];
  currentKeywords: string[];
  applied: number[];
  onApply: (index: number, patch: DraftPatch) => void;
  t: Texts;
};

const parts: { part: ApplyPart; text: RSC }[] = [
  { part: "all", text: RSC.RESEARCHERS_ROUTING_DRAFT_APPLY_ALL_BUTTON },
  { part: "description", text: RSC.RESEARCHERS_ROUTING_DRAFT_APPLY_DESCRIPTION_BUTTON },
  { part: "keywords", text: RSC.RESEARCHERS_ROUTING_DRAFT_APPLY_KEYWORDS_BUTTON }
];

/** 설명 · 키워드 초안과 근거. 받아들인 부분만 폼에 반영된다(저장은 작성자가). 근거 없는 제안은 받아들일 수 없다. */
export function SuggestionsView({ suggestions, currentKeywords, applied, onApply, t }: Props) {
  if (suggestions.length === 0) return <p data-testid="routing-draft-nosuggestions" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_NOSUGGESTIONS_MESSAGE]}</p>;
  return (
    <ol aria-label={t[RSC.RESEARCHERS_ROUTING_DRAFT_SUGGESTIONS_LABEL]} className="grid gap-2">
      {suggestions.map((suggestion, index) => {
        const diff = keywordDiff(currentKeywords, suggestion.keywords);
        const grounded = hasEvidence(suggestion);
        return (
          <li key={index} data-testid="routing-draft-suggestion" data-applied={applied.includes(index)} className="grid gap-1 rounded-md border border-line p-2 text-sm">
            <p data-testid="routing-draft-suggestion-description">{suggestion.description}</p>
            <p className="font-mono text-muted">{suggestion.keywords.join(", ")}</p>
            {diff.added.length > 0 && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_ADDED_LABEL]}: </span>{diff.added.join(", ")}</p>}
            {diff.removed.length > 0 && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_REMOVED_LABEL]}: </span>{diff.removed.join(", ")}</p>}
            {suggestion.rationale && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_RATIONALE_LABEL]}: </span>{suggestion.rationale}</p>}
            <EvidenceList evidence={suggestion.evidence} testId="routing-draft-suggestion-evidence" t={t} />
            {!grounded && <p role="alert" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_DRAFT_NOEVIDENCE_ALERT]}</p>}
            <div className="flex flex-wrap items-center gap-2">
              {parts.map(({ part, text }) => (
                <Button key={part} type="button" variant={part === "all" ? "default" : "outline"} size="sm" data-testid={`routing-draft-apply-${part}`} disabled={!grounded} onClick={() => onApply(index, suggestionPatch(suggestion, part))}>
                  {t[text]}
                </Button>
              ))}
              {applied.includes(index) && <span role="status" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_APPLIED_STATUS]}</span>}
            </div>
          </li>
        );
      })}
    </ol>
  );
}
