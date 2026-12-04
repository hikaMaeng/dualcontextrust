// 정적 검사 경고의 순수 로직: 코드 → 리소스 키, 경고별 세부 글(용어 · 이웃 · 수치).
import type { LintCode, LintWarning } from "dualcontext_domain/common";
import { RSC } from "./resource";

export const lintText: Record<LintCode, RSC> = {
  "empty-description": RSC.RESEARCHERS_ROUTING_LINT_EMPTY_DESCRIPTION_ALERT,
  "short-description": RSC.RESEARCHERS_ROUTING_LINT_SHORT_DESCRIPTION_ALERT,
  "catch-all": RSC.RESEARCHERS_ROUTING_LINT_CATCH_ALL_ALERT,
  "keyword-only-term": RSC.RESEARCHERS_ROUTING_LINT_KEYWORD_ONLY_TERM_ALERT,
  "neighbor-too-similar": RSC.RESEARCHERS_ROUTING_LINT_NEIGHBOR_TOO_SIMILAR_ALERT,
  "missing-router-name": RSC.RESEARCHERS_ROUTING_LINT_MISSING_ROUTER_NAME_ALERT
};

/** 경고 뒤에 붙는 세부(번역하지 않는 값만: 용어, 이웃 이름과 유사도, 수치/기준). 없으면 빈 글. */
export function lintDetail(warning: LintWarning): string {
  const parts: string[] = [];
  if (warning.terms && warning.terms.length > 0) parts.push(warning.terms.join(", "));
  if (warning.neighbor) parts.push(`${warning.neighbor.name} ${warning.neighbor.similarity.toFixed(3)}`);
  if (warning.value !== undefined && warning.threshold !== undefined) parts.push(`${warning.value} / ${warning.threshold}`);
  else if (warning.value !== undefined) parts.push(String(warning.value));
  return parts.join(" · ");
}
