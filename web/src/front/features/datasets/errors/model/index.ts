import { ApiFailure } from "../../client";

// 서버 오류 응답 → 화면이 문구로 바꿀 코드. 화면 문구는 만들지 않는다.
// 서버 정본(목록이 늘면 여기와 resource.ts · ../index.tsx 의 표를 함께 고친다. errors.test.ts 가 서버 소스와 대조한다):
//   - 출처 오류: server/datasets/sources/errors 의 SourceErrorCode. 응답 { error: 메시지, code }(admin/dataset-sources/respond.ts).
//   - 허깅페이스 오류: server/huggingface/errors 의 HfErrorCode + 관리 라우터의 invalid-body · invalid-query. 응답 { error: 코드, message?, access? }.
//   - 업로드 413 · 415 · 507 은 본문이 없거나 JSON 이 아니어도 상태 코드로 출처 오류에 맞춘다.

export const sourceErrorCodes = [
  "invalid-request",
  "invalid-path",
  "not-found",
  "not-a-directory",
  "pgdata",
  "outside-volume",
  "invalid-name",
  "unsupported-format",
  "too-large",
  "too-many-files",
  "insufficient-storage",
  "invalid-upload",
  "not-fixed-shape",
  "source-changed",
  "no-documents"
] as const;
export type SourceErrorCode = (typeof sourceErrorCodes)[number];

export const hfErrorCodes = [
  "no-token",
  "invalid-token",
  "auth-required",
  "not-found",
  "entry-not-found",
  "revision-not-found",
  "gated",
  "forbidden",
  "rate-limited",
  "upstream",
  "viewer-unavailable",
  "bad-request",
  "invalid-body",
  "invalid-query"
] as const;
export type HfErrorCode = (typeof hfErrorCodes)[number];

export type ApiErrorCode = { kind: "source"; code: SourceErrorCode } | { kind: "hf"; code: HfErrorCode } | { kind: "upload"; code: "too-many-uploads" };

/** 상태 코드만으로 뜻이 정해지는 업로드 거부(본문이 없을 때). */
const statusCodes: Partial<Record<number, SourceErrorCode>> = { 413: "too-large", 415: "unsupported-format", 507: "insufficient-storage" };

const isSource = (value: unknown): value is SourceErrorCode => typeof value === "string" && (sourceErrorCodes as readonly string[]).includes(value);
const isHf = (value: unknown): value is HfErrorCode => typeof value === "string" && (hfErrorCodes as readonly string[]).includes(value);

/**
 * 실패에서 오류 코드를 읽는다. 순서: 본문 code(출처) → 본문 error 가 허깅페이스 코드 → 상태 코드(413 · 415 · 507).
 * 알 수 없으면 null(화면은 부르는 쪽의 일반 문구를 쓴다). 네트워크 오류(연결을 먼저 끊은 업로드 거부 등)도 null.
 */
export function errorCodeOf(error: unknown): ApiErrorCode | null {
  if (!(error instanceof ApiFailure)) return null;
  const body = error.body !== null && typeof error.body === "object" ? (error.body as { code?: unknown; error?: unknown }) : {};
  // 동시 업로드 상한은 업로드 경로에서만 나고 빌드 오류 코드가 아니다.
  if (body.code === "too-many-uploads") return { kind: "upload", code: "too-many-uploads" };
  if (isSource(body.code)) return { kind: "source", code: body.code };
  if (isHf(body.error)) return { kind: "hf", code: body.error };
  const byStatus = statusCodes[error.status];
  return byStatus === undefined ? null : { kind: "source", code: byStatus };
}
