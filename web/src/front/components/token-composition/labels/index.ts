import type { FitKind, UsageScopeKind } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { kindText } from "../../budget";
import { RSC } from "../resource";

const scopeKey: Record<UsageScopeKind, RSC> = {
  generation: RSC.COMPOSITION_SCOPE_GENERATION_TEXT,
  compare: RSC.COMPOSITION_SCOPE_COMPARE_TEXT,
  record: RSC.COMPOSITION_SCOPE_RECORD_TEXT
};

const nodeKindKey: Record<string, RSC> = {
  item: RSC.COMPOSITION_KIND_ITEM_TEXT,
  analyze: RSC.COMPOSITION_KIND_ANALYZE_TEXT,
  dedupe: RSC.COMPOSITION_KIND_DEDUPE_TEXT,
  answer: RSC.COMPOSITION_KIND_ANSWER_TEXT,
  evaluate: RSC.COMPOSITION_KIND_EVALUATE_TEXT,
  classic: RSC.COMPOSITION_KIND_CLASSIC_TEXT,
  fit: RSC.COMPOSITION_KIND_FIT_TEXT,
  query: RSC.COMPOSITION_KIND_QUERY_TEXT
};

export const scopeLabel = (scope: UsageScopeKind, t: Texts): string => t[scopeKey[scope]];
/** 여러 실행을 합친 표의 노드 종류 이름. 모르는 종류는 키 그대로. */
export const nodeKindLabel = (kind: string, t: Texts): string => (kind in nodeKindKey ? t[nodeKindKey[kind]] : kind);
export const fitLabel = (kind: FitKind, t: Texts): string => kindText(kind, t);
