// 데이터셋 관리 API 의 요청 · 응답 계약(/api/admin 아래). 경로 표: apps/dualcontext/docs/api.md#데이터셋
import type { Dataset, DatasetBuild, DatasetChunking, DatasetEmbedding, DatasetFormat, DatasetLimits, DatasetMapping, DatasetSource } from "./types.js";

/** 오류 응답(모든 관리 API 공통). 4xx · 5xx 의 본문. */
export type ApiError = { error: string };

// ── 출처(server/admin/dataset-sources) ─────────────────────────────

/**
 * `PUT /dataset-uploads?name=<원래 파일 이름>[&uploadId=<id>]` — 본문은 파일 원시 바이트(Content-Type 무관, express.json 앞에서 처리).
 * uploadId 가 없으면 새 업로드를 만든다. 같은 uploadId 로 여러 번 보내 파일을 더한다. 크기 상한 초과는 413.
 */
export type DatasetUploadResponse = {
  uploadId: string;
  file: { name: string; originalName: string; size: number; sha256: string; format: DatasetFormat | null };
};

/** `GET /dataset-folders?path=<볼륨 상대 경로>` — 빈 path 는 볼륨 최상위의 허용 폴더(workspace 등). pgdata 는 보이지 않는다. */
export type DatasetFolderEntry = { name: string; path: string; kind: "dir" | "file"; size?: number; format?: DatasetFormat | null };
export type DatasetFolderListing = { path: string; entries: DatasetFolderEntry[]; truncated: boolean };

/** `GET /dataset-tables` — 기존 테이블 출처 후보(고정 컬럼 형태인 것만). */
export type DatasetTableInfo = { table: string; rows: number; dimensions: number; mrlDimensions: number | null };

/** `POST /datasets/preview` — 저장 없이 출처를 읽어 파싱 · 매핑 · 청킹 표본을 돌려준다. */
export type DatasetPreviewRequest = {
  source: DatasetSource;
  /** 없으면 자동 추정(suggestedMapping)으로 매핑한다. 표 형태가 아니면 무시. */
  mapping?: DatasetMapping | null;
  /** 없으면 청킹 표본을 만들지 않는다. */
  chunking?: DatasetChunking;
  /** 문서 접두 문구 · 입력 한도 검사용. */
  embedding?: Pick<DatasetEmbedding, "documentPrefix" | "inputLimit">;
  /** 표본 문서 수(기본 20, 상한 200). */
  limit?: number;
};

export type DatasetTokenStats = { min: number; max: number; mean: number; p50: number; p95: number };

export type DatasetPreviewResponse = {
  tabular: boolean;
  /** 표 형태: 열 이름과 표본 행. 아니면 빈 배열. */
  columns: string[];
  rows: Record<string, unknown>[];
  /** 파일 출처(업로드 · 폴더 · HF 원본 파일): 대상 파일 목록(앞부분). */
  files: { path: string; size: number; format: DatasetFormat | null }[];
  /** 전체 파일 수 · 행 수(알면). */
  totalFiles: number | null;
  totalRows: number | null;
  suggestedMapping: DatasetMapping | null;
  /** 매핑을 적용한 표본 문서. */
  documents: { docId: string; sourceId: string; title: string; body: string; embedText: string }[];
  /** 청킹 표본(chunking 을 준 경우). */
  chunks: { docId: string; index: number; text: string; tokens: number }[];
  /**
   * splitSentences: 홀로 한도를 넘어 가운데를 자른 문장 단위 수. midSentenceCuts: 문장 단위 경계가 아닌 청크 경계(시작 · 끝 각각) 수.
   * noOverlapChunks: 겹침을 설정했는데 앞 청크와 겹치지 않는 청크 수. 모두 표본 문서(semantic 이면 의미 청킹 표본)에서 센다.
   */
  stats: { documents: number; chunks: number; tokens: DatasetTokenStats | null; oversized: number; splitSentences: number; midSentenceCuts: number; noOverlapChunks: number } | null;
  /** semantic 방식일 때만: 표본에서 실제로 부른 임베딩과, 출처 전체의 예상 추가 임베딩. 아니면 null. */
  semantic: DatasetSemanticPreview | null;
  /** 실제로 쓴 토크나이저와 임베딩 모델 토크나이저가 아닌 근사치인지. */
  tokenizer: { name: string; approximate: boolean } | null;
  /** 표본 비율로 늘린 예상 청크 수(모르면 null). */
  estimatedChunks: number | null;
  /** 건너뛴 파일 · 한도 초과 · 근사 토크나이저 같은 안내(표시용 코드). */
  warnings: { code: DatasetWarningCode; detail?: string }[];
};

/**
 * 의미 청킹 미리보기. 표본 문서 일부만 임베딩한다(sampledDocuments ≤ stats 의 문서 수 정책은 서버 preview 의 상한).
 * embedInputs · embedCalls: 이번 미리보기가 임베딩 서버에 보낸 글 · 요청 수(캐시로 재사용한 글은 cachedInputs 에 따로 센다).
 * estimatedInputs · estimatedCalls: 출처 전체를 빌드할 때 청킹용으로 추가될 임베딩 글 · 요청 수의 추정(문장 단위 수 기준 상한, 모르면 null).
 * fallbackDocuments: 문장 단위가 상한을 넘거나 3개 미만이라 임베딩 없이 recursive 로 처리한 표본 문서 수.
 */
export type DatasetSemanticPreview = {
  sampledDocuments: number;
  units: number;
  embedInputs: number;
  cachedInputs: number;
  embedCalls: number;
  ms: number;
  estimatedInputs: number | null;
  estimatedCalls: number | null;
  fallbackDocuments: number;
};

export type DatasetWarningCode =
  | "approximate-tokenizer"
  | "split-sentences"
  | "semantic-failed"
  | "oversized-chunks"
  | "input-limit-exceeded"
  | "unsupported-files"
  | "file-too-large"
  | "too-many-files"
  | "gated-dataset"
  | "no-parquet"
  | "truncated-preview";

// ── 데이터셋 · 빌드 · 시험 검색(server/admin/datasets) ─────────────

/** `POST /datasets` · `PUT /datasets/:id` 본문. 응답은 Dataset. 이름 중복은 409. */
export type DatasetInput = {
  name: string;
  description?: string;
  source: DatasetSource;
  mapping: DatasetMapping | null;
  chunking: DatasetChunking;
  embedding: DatasetEmbedding;
  limits?: Partial<DatasetLimits>;
  license?: string | null;
};

/** `GET /datasets` 응답. `GET /datasets/:id` 는 Dataset 하나. `DELETE /datasets/:id` 는 204, 조사원이 참조 중이면 409 { error, usedBy }. */
export type DatasetList = Dataset[];
export type DatasetInUseError = ApiError & { usedBy: { id: number; name: string }[] };

/** `POST /datasets/probe` — 임베딩 모델의 원본 차원을 시험 임베딩으로 잰다. */
export type DatasetProbeRequest = { model: string; documentPrefix?: string };
export type DatasetProbeResponse = { model: string; dimensions: number; ms: number };

/**
 * `POST /datasets/:id/builds` — 새 빌드를 큐에 넣는다(202, DatasetBuild). 동시 빌드 1개, 나머지는 queued.
 * `GET /datasets/:id/builds` — 최근 빌드 목록(새것 먼저). `GET /datasets/:id/builds/:buildId` — 하나(진행 폴링).
 * `POST /datasets/:id/builds/:buildId/cancel` — 취소(202, DatasetBuild). 끝난 빌드는 409.
 */
export type DatasetBuildRequest = { resync?: boolean };
export type DatasetBuildList = DatasetBuild[];

/** `POST /datasets/:id/search` — 활성 빌드에서 시험 검색(점수 표시). 활성 빌드가 없으면 409. */
export type DatasetSearchRequest = { query: string; topK?: number; perDoc?: number; minScore?: number; identifierSearch?: boolean };
export type DatasetSearchHit = { id: number; docId: string; sourceId: string; chunkIndex: number; title: string; body: string; score: number | null; match?: "identifier" };
export type DatasetSearchResponse = { hits: DatasetSearchHit[]; model: string; dimensions: number; mrlDimensions: number | null; buildId: number; ms: number };
