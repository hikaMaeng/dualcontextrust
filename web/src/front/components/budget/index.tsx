import type { ContextSize, FitKind, FitMethod, FitReport } from "dualcontext_domain/common";
import type { Texts } from "../../i18n";
import { formatCount } from "../token-usage/format";
import { RSC } from "./resource";

/** 계약의 값마다 키 하나. 값이 늘면 Record 가 컴파일 오류로 알려 준다. */
const sizeKey: Record<ContextSize, RSC> = { small: RSC.BUDGET_SIZE_SMALL_TEXT, medium: RSC.BUDGET_SIZE_MEDIUM_TEXT, large: RSC.BUDGET_SIZE_LARGE_TEXT };
const kindKey: Record<FitKind, RSC> = { output: RSC.BUDGET_KIND_OUTPUT_TEXT, provided: RSC.BUDGET_KIND_PROVIDED_TEXT, materials: RSC.BUDGET_KIND_MATERIALS_TEXT, final: RSC.BUDGET_KIND_FINAL_TEXT };
const methodKey: Record<FitMethod, RSC> = {
  "as-is": RSC.BUDGET_METHOD_ASIS_TEXT,
  cleaned: RSC.BUDGET_METHOD_CLEANED_TEXT,
  compressed: RSC.BUDGET_METHOD_COMPRESSED_TEXT,
  cut: RSC.BUDGET_METHOD_CUT_TEXT,
  trimmed: RSC.BUDGET_METHOD_TRIMMED_TEXT
};

export const sizeText = (size: ContextSize | null | undefined, t: Texts): string => (size ? t[sizeKey[size]] : t[RSC.BUDGET_SIZE_NONE_TEXT]);
export const kindText = (kind: FitKind, t: Texts): string => t[kindKey[kind]];
export const methodText = (method: FitMethod, t: Texts): string => t[methodKey[method]];

type ListProps = { fits: FitReport[]; /** 노드 키를 사람이 읽는 이름으로. 없으면 키 그대로. */ name?: (node: string) => string; testId: string; t: Texts };

/**
 * 맞춘 기록: 어디서(종류) 무엇을 했나(방법), 토큰이 얼마에서 얼마로, 상한, 지킨 표기. 지킨 표기는 질의에 닿는 단락의 수치 · 식별자 · 출처 번호 중 남은 수다.
 * 새 수치는 원문에 없는데 생긴 수(축약이 지어낸 값의 신호)이고 0 이 정상이다.
 */
export function FitList({ fits, name, testId, t }: ListProps) {
  return (
    <ul data-testid={testId} className="grid gap-1">
      {fits.map((fit, index) => (
        <li key={`${fit.node}-${fit.kind}-${index}`} data-testid="budget-fit" data-node={fit.node} data-kind={fit.kind} data-method={fit.method} data-before={fit.before} data-after={fit.after} data-cap={fit.cap} className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 rounded border border-line px-2 py-1">
          <strong>{name ? name(fit.node) : fit.node}</strong>
          {fit.researcher !== undefined && <span data-testid="budget-fit-researcher">{fit.researcher}</span>}
          <span className="text-muted">{kindText(fit.kind, t)} · {methodText(fit.method, t)}</span>
          <span className="tabular-nums">{formatCount(fit.before)} → {formatCount(fit.after)}</span>
          <span className="tabular-nums text-muted">{t[RSC.BUDGET_CAP_LABEL]} {formatCount(fit.cap)}</span>
          {fit.priority.total > 0 && <span data-testid="budget-fit-kept" className="tabular-nums text-muted">{t[RSC.BUDGET_KEPT_LABEL]} {fit.priority.kept}/{fit.priority.total}</span>}
          {fit.added > 0 && <span data-testid="budget-fit-added" className="tabular-nums text-danger">{t[RSC.BUDGET_ADDED_LABEL]} {fit.added}</span>}
          {fit.attempts > 0 && <span className="tabular-nums text-muted">{t[RSC.BUDGET_ATTEMPTS_LABEL]} {fit.attempts}</span>}
          {fit.error && <span className="text-danger">{t[RSC.BUDGET_ERROR_LABEL]}: {fit.error}</span>}
        </li>
      ))}
    </ul>
  );
}
