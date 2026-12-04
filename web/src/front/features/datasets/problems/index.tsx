import type { Texts } from "../../../i18n";
import type { DraftProblem } from "../model";
import { RSC } from "./resource";

/** 저장 전 문제 코드 → 리소스 키. 코드가 늘면 여기와 resource.ts 에 함께 더한다. */
export const problemKeys: Record<DraftProblem, RSC> = {
  "name-required": RSC.DATASETS_PROBLEMS_NAME_REQUIRED_ALERT,
  "source-required": RSC.DATASETS_PROBLEMS_SOURCE_REQUIRED_ALERT,
  "mapping-body-required": RSC.DATASETS_PROBLEMS_MAPPING_BODY_REQUIRED_ALERT,
  "chunk-max-invalid": RSC.DATASETS_PROBLEMS_CHUNK_MAX_INVALID_ALERT,
  "chunk-overlap-invalid": RSC.DATASETS_PROBLEMS_CHUNK_OVERLAP_INVALID_ALERT,
  "chunk-min-invalid": RSC.DATASETS_PROBLEMS_CHUNK_MIN_INVALID_ALERT,
  "chunk-semantic-invalid": RSC.DATASETS_PROBLEMS_CHUNK_SEMANTIC_INVALID_ALERT,
  "embedding-model-required": RSC.DATASETS_PROBLEMS_EMBEDDING_MODEL_REQUIRED_ALERT,
  "embedding-dimensions-required": RSC.DATASETS_PROBLEMS_EMBEDDING_DIMENSIONS_REQUIRED_ALERT,
  "mrl-required": RSC.DATASETS_PROBLEMS_MRL_REQUIRED_ALERT,
  "mrl-too-large": RSC.DATASETS_PROBLEMS_MRL_TOO_LARGE_ALERT
};

/** 저장을 막는 문제 목록(만들기 카드 · 해당 카드가 함께 보인다). */
export function DraftProblems({ problems, testId = "dataset-problems", t }: { problems: DraftProblem[]; testId?: string; t: Texts }) {
  if (problems.length === 0) return null;
  return (
    <ul aria-label={t[RSC.DATASETS_PROBLEMS_LIST_LABEL]} data-testid={testId} className="grid gap-1 text-sm text-danger">
      {problems.map((problem) => (
        <li key={problem} data-problem={problem}>{t[problemKeys[problem]]}</li>
      ))}
    </ul>
  );
}
