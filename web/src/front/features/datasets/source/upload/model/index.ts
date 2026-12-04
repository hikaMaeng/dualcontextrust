import type { DatasetFormat, UploadSource } from "dualcontext_domain/common";

// 업로드 출처의 순수 함수: 형식 판정 · 올리기 전 검사 · 업로드 결과 반영.

const extensions: Record<string, DatasetFormat> = {
  csv: "csv",
  jsonl: "jsonl",
  ndjson: "jsonl",
  json: "json",
  md: "markdown",
  markdown: "markdown",
  txt: "text",
  parquet: "parquet",
  pdf: "pdf",
  docx: "docx"
};

/** 파일 고르기 창의 accept 값(확장자 목록). 화면에 보이지 않는다. */
export const acceptedExtensions = Object.keys(extensions).map((ext) => `.${ext}`).join(",");

/** 파일 이름의 확장자로 형식을 정한다. 서버 formatOf 와 같은 규칙이며 서버가 정본이다. */
export function formatOfName(name: string): DatasetFormat | null {
  const ext = name.toLowerCase().split(".").pop() ?? "";
  return name.includes(".") ? (extensions[ext] ?? null) : null;
}

export type UploadProblem = "unsupported" | "too-large";

/** 올리기 전에 막을 문제. 크기 상한은 데이터셋 limits.maxFileBytes. */
export function uploadProblem(file: { name: string; size: number }, maxFileBytes: number): UploadProblem | null {
  if (formatOfName(file.name) === null) return "unsupported";
  if (file.size > maxFileBytes) return "too-large";
  return null;
}

/** 업로드 응답을 출처에 더한다(같은 이름은 한 번만). */
export function withUploaded(source: UploadSource | null, uploadId: string, fileName: string): UploadSource {
  const files = source !== null && source.uploadId === uploadId ? source.files : [];
  return { kind: "upload", uploadId, files: files.includes(fileName) ? files : [...files, fileName] };
}

/** 출처에서 파일 하나를 뺀다(서버 파일 지우기는 화면이 먼저 부르고, 이 함수는 데이터셋 대상 목록만 고친다). */
export function withoutFile(source: UploadSource, fileName: string): UploadSource {
  return { ...source, files: source.files.filter((name) => name !== fileName) };
}

/**
 * 다음 파일을 더할 uploadId. 목록이 비었으면 새 업로드로 시작한다(마지막 파일을 지우면 서버가 업로드 폴더도 지우므로 옛 id 로 보내면 404).
 */
export function uploadTarget(source: UploadSource | null): string | undefined {
  return source !== null && source.files.length > 0 ? source.uploadId : undefined;
}

/** 바이트를 사람이 읽는 크기로(KB · MB 단위 기호는 국제 표기라 번역하지 않는다). */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
