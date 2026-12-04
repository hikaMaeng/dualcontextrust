// 초안 제안의 순수 로직: 제안 → 폼 패치, 키워드 차이, 근거 유무.
import type { DraftSuggestion, Evidence, ResearcherDraft } from "dualcontext_domain/common";

export type ApplyPart = "all" | "description" | "keywords";
export type DraftPatch = Partial<Pick<ResearcherDraft, "description" | "keywords" | "routing">>;

/** 받아들일 부분만 담은 패치. all 이면 제안에 routing 이 있을 때 그것도 담는다. */
export function suggestionPatch(suggestion: DraftSuggestion, part: ApplyPart): DraftPatch {
  if (part === "description") return { description: suggestion.description };
  if (part === "keywords") return { keywords: suggestion.keywords };
  return { description: suggestion.description, keywords: suggestion.keywords, ...(suggestion.routing ? { routing: suggestion.routing } : {}) };
}

/** 지금 키워드와 제안 키워드의 차이(대소문자 · 앞뒤 공백 무시). */
export function keywordDiff(current: string[], proposed: string[]): { added: string[]; removed: string[]; kept: string[] } {
  const norm = (term: string) => term.trim().toLowerCase();
  const now = new Set(current.map(norm));
  const next = new Set(proposed.map(norm));
  return {
    added: proposed.filter((term) => !now.has(norm(term))),
    removed: current.filter((term) => !next.has(norm(term))),
    kept: proposed.filter((term) => now.has(norm(term)))
  };
}


/** 근거 없는 제안은 받아들일 수 없다(R2 인수 기준: 모든 제안에 근거가 있다). */
export function hasEvidence(suggestion: { evidence: Evidence[] }): boolean {
  return suggestion.evidence.length > 0;
}

/** 비율(0..1)을 백분율 글로. */
export function percent(share: number): string {
  return `${Math.round(share * 100)}%`;
}
