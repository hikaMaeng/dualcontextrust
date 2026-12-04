import type { DatasetWarningCode } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { RSC } from "./resource";

/** 미리보기 안내 코드 → 리소스 키. 코드가 늘면 여기와 resource.ts 에 함께 더한다. */
const keys: Record<DatasetWarningCode, RSC> = {
  "approximate-tokenizer": RSC.DATASETS_WARNINGS_APPROXIMATE_TOKENIZER_ALERT,
  "oversized-chunks": RSC.DATASETS_WARNINGS_OVERSIZED_CHUNKS_ALERT,
  "split-sentences": RSC.DATASETS_WARNINGS_SPLIT_SENTENCES_ALERT,
  "semantic-failed": RSC.DATASETS_WARNINGS_SEMANTIC_FAILED_ALERT,
  "input-limit-exceeded": RSC.DATASETS_WARNINGS_INPUT_LIMIT_EXCEEDED_ALERT,
  "unsupported-files": RSC.DATASETS_WARNINGS_UNSUPPORTED_FILES_ALERT,
  "file-too-large": RSC.DATASETS_WARNINGS_FILE_TOO_LARGE_ALERT,
  "too-many-files": RSC.DATASETS_WARNINGS_TOO_MANY_FILES_ALERT,
  "gated-dataset": RSC.DATASETS_WARNINGS_GATED_DATASET_ALERT,
  "no-parquet": RSC.DATASETS_WARNINGS_NO_PARQUET_ALERT,
  "truncated-preview": RSC.DATASETS_WARNINGS_TRUNCATED_PREVIEW_ALERT
};

type Props = {
  warnings: { code: DatasetWarningCode; detail?: string }[];
  /** 이 카드에 보일 코드만(없으면 전부). */
  only?: DatasetWarningCode[];
  t: Texts;
};

/** 미리보기 안내 목록. detail(파일 이름 등 데이터)은 문구 뒤에 그대로 붙인다. */
export function PreviewWarnings({ warnings, only, t }: Props) {
  const shown = only === undefined ? warnings : warnings.filter((warning) => only.includes(warning.code));
  if (shown.length === 0) return null;
  return (
    <ul aria-label={t[RSC.DATASETS_WARNINGS_LIST_LABEL]} data-testid="dataset-warnings" className="grid gap-1 text-sm text-danger">
      {shown.map((warning, index) => (
        <li key={`${warning.code}-${index}`} data-warning={warning.code}>
          {t[keys[warning.code]]}
          {warning.detail !== undefined && <span className="ms-1 font-mono text-xs text-muted">{warning.detail}</span>}
        </li>
      ))}
    </ul>
  );
}
