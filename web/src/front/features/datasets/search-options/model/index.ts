import { datasetSearchDefaults } from "dualcontext_domain/common";

// 데이터셋 조사원(config.datasetId)의 검색 옵션 ↔ 폼 값. 서버 스키마: server/admin/researchers 의 pgvectorDatasetConfig
// (perDoc 1~20 정수 · minScore 0~1 · identifierSearch 불리언, 모두 생략 가능). snippetChars 는 데이터셋 조사원에 없다(청크 전체를 싣는다).
// 옛 테이블 조사원의 minScore · identifierSearch 는 폼 모델의 pgExtra 가 따로 보존하므로 여기 값과 섞이지 않는다.

/** 식별자 검색: auto = 생략(행 수 임계 이하일 때만 켬) · on = true · off = false. */
export type IdentifierSearchMode = "auto" | "on" | "off";

/** 입력란 글 그대로(빈 글 = 생략해 서버 기본값). */
export type SearchOptionsForm = { perDoc: string; minScore: string; identifierSearch: IdentifierSearchMode };

/** 데이터셋 조사원 설정에서 폼이 직접 고치는 키. */
export const searchOptionKeys = ["perDoc", "minScore", "identifierSearch"] as const;

export const blankSearchOptions: SearchOptionsForm = { perDoc: "", minScore: "", identifierSearch: "auto" };

/** 저장된 config 를 폼 값으로. 없는 값은 빈 글(서버 기본값). */
export function searchOptionsFromConfig(config: Record<string, unknown>): SearchOptionsForm {
  const perDoc = typeof config.perDoc === "number" ? String(config.perDoc) : "";
  const minScore = typeof config.minScore === "number" ? String(config.minScore) : "";
  const identifierSearch: IdentifierSearchMode = config.identifierSearch === true ? "on" : config.identifierSearch === false ? "off" : "auto";
  return { perDoc, minScore, identifierSearch };
}

/** 폼 값을 config 조각으로. 빈 값 · auto 는 키를 넣지 않는다(서버가 기본값을 쓴다). */
export function searchOptionsToConfig(form: SearchOptionsForm): { perDoc?: number; minScore?: number; identifierSearch?: boolean } {
  return {
    ...(form.perDoc.trim() !== "" ? { perDoc: Number(form.perDoc) } : {}),
    ...(form.minScore.trim() !== "" ? { minScore: Number(form.minScore) } : {}),
    ...(form.identifierSearch !== "auto" ? { identifierSearch: form.identifierSearch === "on" } : {})
  };
}

export type SearchOptionProblem = "per-doc-invalid" | "min-score-invalid";

/** 서버 스키마와 같은 범위 검사(perDoc 1~20 정수, minScore 0~1). 빈 값은 문제 아님. */
export function searchOptionProblems(form: SearchOptionsForm): SearchOptionProblem[] {
  const problems: SearchOptionProblem[] = [];
  const perDoc = Number(form.perDoc);
  if (form.perDoc.trim() !== "" && !(Number.isInteger(perDoc) && perDoc >= 1 && perDoc <= 20)) problems.push("per-doc-invalid");
  const minScore = Number(form.minScore);
  if (form.minScore.trim() !== "" && !(Number.isFinite(minScore) && minScore >= 0 && minScore <= 1)) problems.push("min-score-invalid");
  return problems;
}

/** 입력란 자리표시용 서버 기본값. */
export const searchOptionDefaults = { perDoc: datasetSearchDefaults.perDoc, minScore: datasetSearchDefaults.minScore, identifierRowThreshold: datasetSearchDefaults.identifierRowThreshold };
