// 조사원 라우팅 프로필(R4 실험 필드) 편집의 순수 로직.
import type { ResearcherRoutingProfile } from "dualcontext_domain/common";

/** 예시 질의 상한(예시가 많은 조사원이 유리해지는 것을 막는 화면 상한). */
export const maxExamples = 20;

/** 줄마다 예시 질의 하나. 빈 줄 · 중복은 뺀다. */
export function parseExamples(text: string): string[] {
  const seen = new Set<string>();
  const list: string[] = [];
  for (const line of text.split(/\r?\n/)) {
    const value = line.trim();
    if (value === "" || seen.has(value)) continue;
    seen.add(value);
    list.push(value);
  }
  return list.slice(0, maxExamples);
}

/** 빈 필드는 빼고, 모두 비면 null(저장 본문에서 프로필이 없는 것과 같다). */
export function normalizeProfile(profile: ResearcherRoutingProfile | null | undefined): ResearcherRoutingProfile | null {
  if (!profile) return null;
  const next: ResearcherRoutingProfile = {};
  if (profile.embeddingText && profile.embeddingText.trim() !== "") next.embeddingText = profile.embeddingText;
  if (profile.scope && profile.scope.trim() !== "") next.scope = profile.scope;
  if (profile.exclude && profile.exclude.trim() !== "") next.exclude = profile.exclude;
  if (profile.examples && profile.examples.length > 0) next.examples = profile.examples;
  return Object.keys(next).length > 0 ? next : null;
}

/** 필드 하나를 바꾼 프로필. */
export function withField<K extends keyof ResearcherRoutingProfile>(profile: ResearcherRoutingProfile | null | undefined, key: K, value: ResearcherRoutingProfile[K]): ResearcherRoutingProfile | null {
  return normalizeProfile({ ...(profile ?? {}), [key]: value });
}

/** 두 목록이 같은 순서로 같은가. */
export function sameList(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((value, index) => value === b[index]);
}
