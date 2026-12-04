import type { DatasetBuildErrorCode } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { cn } from "../../../lib/utils";
import { errorCodeOf, type ApiErrorCode, type HfErrorCode, type SourceErrorCode } from "./model";
import { RSC } from "./resource";

/** 출처 오류 코드 → 리소스 키. 서버 SourceErrorCode 가 늘면 컴파일 오류 + errors.test.ts 실패로 드러난다. */
const sourceKeys: Record<SourceErrorCode, RSC> = {
  "invalid-request": RSC.DATASETS_ERRORS_SOURCE_INVALID_REQUEST_ALERT,
  "invalid-path": RSC.DATASETS_ERRORS_SOURCE_INVALID_PATH_ALERT,
  "not-found": RSC.DATASETS_ERRORS_SOURCE_NOT_FOUND_ALERT,
  "not-a-directory": RSC.DATASETS_ERRORS_SOURCE_NOT_A_DIRECTORY_ALERT,
  pgdata: RSC.DATASETS_ERRORS_SOURCE_PGDATA_ALERT,
  "outside-volume": RSC.DATASETS_ERRORS_SOURCE_OUTSIDE_VOLUME_ALERT,
  "invalid-name": RSC.DATASETS_ERRORS_SOURCE_INVALID_NAME_ALERT,
  "unsupported-format": RSC.DATASETS_ERRORS_SOURCE_UNSUPPORTED_FORMAT_ALERT,
  "too-large": RSC.DATASETS_ERRORS_SOURCE_TOO_LARGE_ALERT,
  "too-many-files": RSC.DATASETS_ERRORS_SOURCE_TOO_MANY_FILES_ALERT,
  "insufficient-storage": RSC.DATASETS_ERRORS_SOURCE_INSUFFICIENT_STORAGE_ALERT,
  "invalid-upload": RSC.DATASETS_ERRORS_SOURCE_INVALID_UPLOAD_ALERT,
  "not-fixed-shape": RSC.DATASETS_ERRORS_SOURCE_NOT_FIXED_SHAPE_ALERT,
  "source-changed": RSC.DATASETS_ERRORS_SOURCE_SOURCE_CHANGED_ALERT,
  "no-documents": RSC.DATASETS_ERRORS_SOURCE_NO_DOCUMENTS_ALERT
};

/** 허깅페이스 오류 코드 → 리소스 키. */
const hfKeys: Record<HfErrorCode, RSC> = {
  "no-token": RSC.DATASETS_ERRORS_HF_NO_TOKEN_ALERT,
  "invalid-token": RSC.DATASETS_ERRORS_HF_INVALID_TOKEN_ALERT,
  "auth-required": RSC.DATASETS_ERRORS_HF_AUTH_REQUIRED_ALERT,
  "not-found": RSC.DATASETS_ERRORS_HF_NOT_FOUND_ALERT,
  "entry-not-found": RSC.DATASETS_ERRORS_HF_ENTRY_NOT_FOUND_ALERT,
  "revision-not-found": RSC.DATASETS_ERRORS_HF_REVISION_NOT_FOUND_ALERT,
  gated: RSC.DATASETS_ERRORS_HF_GATED_ALERT,
  forbidden: RSC.DATASETS_ERRORS_HF_FORBIDDEN_ALERT,
  "rate-limited": RSC.DATASETS_ERRORS_HF_RATE_LIMITED_ALERT,
  upstream: RSC.DATASETS_ERRORS_HF_UPSTREAM_ALERT,
  "viewer-unavailable": RSC.DATASETS_ERRORS_HF_VIEWER_UNAVAILABLE_ALERT,
  "bad-request": RSC.DATASETS_ERRORS_HF_BAD_REQUEST_ALERT,
  "invalid-body": RSC.DATASETS_ERRORS_HF_INVALID_BODY_ALERT,
  "invalid-query": RSC.DATASETS_ERRORS_HF_INVALID_QUERY_ALERT
};

/**
 * 빌드 실패 코드(DatasetBuild.errorCode, 정본은 도메인 DatasetBuildErrorCode) → 리소스 키. 출처 오류는 출처 표를 그대로 쓴다.
 * 도메인 코드가 늘면 이 Record 가 컴파일 오류로 알린다.
 */
const buildKeys: Record<DatasetBuildErrorCode, RSC> = {
  ...sourceKeys,
  "chunk-limit": RSC.DATASETS_ERRORS_BUILD_CHUNK_LIMIT_ALERT,
  embedding: RSC.DATASETS_ERRORS_BUILD_EMBEDDING_ALERT,
  "embedding-dimensions": RSC.DATASETS_ERRORS_BUILD_EMBEDDING_DIMENSIONS_ALERT,
  "model-not-configured": RSC.DATASETS_ERRORS_BUILD_MODEL_NOT_CONFIGURED_ALERT,
  "invalid-embedding": RSC.DATASETS_ERRORS_BUILD_INVALID_EMBEDDING_ALERT,
  tokenizer: RSC.DATASETS_ERRORS_BUILD_TOKENIZER_ALERT,
  "crash-loop": RSC.DATASETS_ERRORS_BUILD_CRASH_LOOP_ALERT,
  "dataset-deleted": RSC.DATASETS_ERRORS_BUILD_DATASET_DELETED_ALERT,
  internal: RSC.DATASETS_ERRORS_BUILD_INTERNAL_ALERT
};

/** 빌드 실패 코드의 리소스 키. */
export function buildErrorKey(code: DatasetBuildErrorCode): RSC {
  return buildKeys[code];
}

/** 오류 코드의 리소스 키. */
export function errorKey(code: ApiErrorCode): RSC {
  if (code.kind === "upload") return RSC.DATASETS_ERRORS_SOURCE_TOO_MANY_UPLOADS_ALERT;
  return code.kind === "source" ? sourceKeys[code.code] : hfKeys[code.code];
}

/** 실패를 사람이 읽는 문구로. 코드를 알 수 없으면 부르는 쪽의 일반 문구(fallback). */
export function errorText(error: unknown, fallback: string, t: Texts): string {
  const code = errorCodeOf(error);
  return code === null ? fallback : t[errorKey(code)];
}

/** role=alert 오류 줄. data-error-code 에 코드를 남겨 브라우저 시험이 문구 대신 코드로 확인할 수 있게 한다. */
export function ApiErrorAlert({ error, fallback, className, t }: { error: unknown; fallback: string; className?: string; t: Texts }) {
  const code = errorCodeOf(error);
  return (
    <p role="alert" data-error-code={code === null ? undefined : `${code.kind}:${code.code}`} className={cn("text-sm text-danger", className)}>
      {code === null ? fallback : t[errorKey(code)]}
    </p>
  );
}
