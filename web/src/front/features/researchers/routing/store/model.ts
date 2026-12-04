// 상점이 쓰는 순수 판정: 초안 지문(자동 재계산 · 「오래됨」 판정), 질의 세트 지문.
import type { ResearcherDraft, RoutingCheck, RoutingQueryInput } from "dualcontext_domain/common";

/** 문자열의 짧은 해시(FNV-1a 32비트, 16진). 같은 글이면 같은 값이다. */
export function hash(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, "0");
}

/** 키를 정렬한 JSON(객체 키 순서가 달라도 같은 값이면 같은 글). */
export function stableJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableJson).join(",")}]`;
  if (value && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>).filter(([, v]) => v !== undefined).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${stableJson(v)}`).join(",")}}`;
  }
  return JSON.stringify(value ?? null);
}

/** 라우팅 결과를 바꾸는 초안 필드의 지문. 폼이 렌더마다 새 객체를 줘도 내용이 같으면 같다. */
export function draftFingerprint(draft: ResearcherDraft): string {
  const { id, name, description, keywords, type, config, groupId, enabled, router, routing } = draft;
  return hash(stableJson({ id, name, description, keywords, type, config, groupId, enabled, router, routing: routing ?? null }));
}

/** 질의 세트의 지문(글 · 기대 · 목적 · 종류). */
export function queriesFingerprint(queries: RoutingQueryInput[]): string {
  return hash(stableJson(queries.map((q) => [q.text, q.expect, q.purpose, q.kind, q.expectedOthers])));
}

/**
 * 점검 기록이 오래됐는가: 서버가 판정한 stale(조사원 · 라우터 · 모델 설정이 바뀜) 이거나, 지금 화면의 초안이 점검한 초안과 다르다.
 * 이유를 함께 돌려준다(server · draft).
 */
export function staleReason(check: RoutingCheck, current: ResearcherDraft): "server" | "draft" | null {
  if (check.stale) return "server";
  return draftFingerprint(check.snapshot.draft) === draftFingerprint(current) ? null : "draft";
}

/** 점검 작업이 끝난 상태인가(더 폴링하지 않는다). */
export function isTerminal(status: RoutingCheck["status"]): boolean {
  return status === "done" || status === "failed" || status === "cancelled";
}
