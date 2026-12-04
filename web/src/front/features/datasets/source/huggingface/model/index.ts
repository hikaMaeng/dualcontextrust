import type { HfAccess, HfSplitsResponse, HuggingFaceSource } from "dualcontext_domain/common";

// Hugging Face 출처의 순수 함수: 저장소 이름 검사 · 하위 집합/분할 기본 선택.

/** `owner/name` 형태인가. */
export function isRepoId(text: string): boolean {
  return /^[A-Za-z0-9][\w.-]*\/[\w.-]+$/.test(text.trim());
}

/**
 * 하위 집합 · 분할을 고른다. 원하는 값이 있으면 그것, 없으면 default · train 을, 그것도 없으면 첫 항목.
 * 하위 집합이 하나도 없으면 빈 문자열.
 */
export function pickSplit(splits: HfSplitsResponse, config?: string, split?: string): { config: string; split: string } {
  const configs = splits.configs;
  const chosen = configs.find((item) => item.config === config) ?? configs.find((item) => item.config === "default") ?? configs[0];
  if (chosen === undefined) return { config: "", split: "" };
  const names = chosen.splits.map((item) => item.split);
  const name = split !== undefined && names.includes(split) ? split : names.includes("train") ? "train" : (names[0] ?? "");
  return { config: chosen.config, split: name };
}

/** 고른 분할의 행 수(모르면 null). */
export function splitRows(splits: HfSplitsResponse, config: string, split: string): number | null {
  return splits.configs.find((item) => item.config === config)?.splits.find((item) => item.split === split)?.rows ?? null;
}

/** 저장소를 고른 직후의 출처(분할을 읽기 전: 하위 집합 · 분할은 비어 있다). */
export function sourceForRepo(previous: HuggingFaceSource | null, repo: string): HuggingFaceSource {
  if (previous !== null && previous.repo === repo) return previous;
  return { kind: "huggingface", repo, config: "", split: "", maxRows: previous?.maxRows ?? null };
}

/** 분할 목록 캐시 키: 저장소 + 고정 revision(없으면 지금 main). 둘 중 하나가 바뀌면 다시 읽는다. */
export function splitsKey(repo: string, revision: string | undefined): string {
  return `${repo}@${revision ?? ""}`;
}

/** 적재가 막힐 접근 상태인가(승인 대기 · 권한 없음). */
export function accessBlocked(access: HfAccess): boolean {
  return access === "pending" || access === "none";
}
