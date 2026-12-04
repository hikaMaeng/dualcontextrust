import type { Researcher } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { readinessKeys } from "../labels";
import { pendingReadiness } from "./model";
import { RSC } from "./resource";

/**
 * 데이터셋 조사원의 「준비 중」 배지(활성 빌드가 없음 → 라우팅 후보에서 빠짐). 조사원 목록 행과 조사원 폼 머리가 함께 쓴다.
 * 글은 준비 상태(준비 중 · 실패 · 만든 적 없음), 접근 가능한 설명은 라우팅 제외 안내.
 */
export function ReadinessBadge({ item, testId, t }: { item: Pick<Researcher, "type" | "datasetReadiness">; testId: string; t: Texts }) {
  const readiness = pendingReadiness(item);
  if (readiness === null) return null;
  return (
    <span
      data-testid={testId}
      data-readiness={readiness}
      title={t[RSC.DATASETS_READINESS_BADGE_EXCLUDED_MESSAGE]}
      className={readiness === "failed" ? "shrink-0 rounded border border-danger px-1.5 text-xs text-danger" : "shrink-0 rounded border border-line px-1.5 text-xs text-muted"}
    >
      {t[readinessKeys[readiness]]}
      <span className="sr-only"> {t[RSC.DATASETS_READINESS_BADGE_EXCLUDED_MESSAGE]}</span>
    </span>
  );
}
