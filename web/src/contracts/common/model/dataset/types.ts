// 데이터셋: 출처 + 필드 매핑 + 청킹 + 임베딩 + 활성 빌드. 설계: apps/dualcontext/docs/dataset-design.md
// 조사원(pgvector 타입)은 config.datasetId 로 데이터셋을 가리킨다. 테이블 · 컬럼 이름은 서버가 만들고 화면에 보이지 않는다.
import type { RunUsage } from "../usage/index.js";

/** 파서가 읽는 형식. 업로드 · 폴더 파일은 확장자로, HF 는 변환본(parquet) 또는 원본 파일 확장자로 정한다. */
export type DatasetFormat = "csv" | "jsonl" | "json" | "markdown" | "text" | "parquet" | "pdf" | "docx";

/** 업로드: 볼륨 `datasets/uploads/<uploadId>/` 에 저장된 파일들(정리된 파일 이름). */
export type UploadSource = { kind: "upload"; uploadId: string; files: string[] };

/**
 * Hugging Face 데이터셋. 미리보기는 datasets-server, 전체 적재는 Parquet 변환본(없으면 저장소 원본 파일).
 * revision 은 빌드가 시작할 때 commit sha 로 고정해 빌드의 revision 에 남긴다(여기 값은 사용자가 고정을 원할 때만).
 */
export type HuggingFaceSource = {
  kind: "huggingface";
  /** `owner/name`. */
  repo: string;
  /** 하위 집합(config). 없으면 "default". */
  config: string;
  split: string;
  /** 행 상한. null 이면 전체(데이터셋 청크 상한은 따로 적용된다). */
  maxRows: number | null;
  revision?: string;
};

/** 폴더: 데이터 볼륨 안의 상대 경로(예: `workspace/<project>/docs`)와 포함 · 제외 glob(그 폴더 기준). */
export type FolderSource = { kind: "folder"; path: string; include: string[]; exclude: string[] };

/**
 * 기존 테이블: 고정 컬럼 형태(id, source_id, title, body, embedding, embedding_mrl)의 테이블. 차원은 DB 에서 읽고 모델만 사용자가 선언한다.
 * idColumn: source_id 가 질의의 번호 참조(「질문 61」)로 찾을 만한 번호 열인지(옛 config.table 조사원의 idColumn 과 같은 뜻). 생략 = 아님(번호 참조를 하지 않는다).
 */
export type TableSource = { kind: "table"; table: string; idColumn?: boolean };

export type DatasetSource = UploadSource | HuggingFaceSource | FolderSource | TableSource;
export type DatasetSourceKind = DatasetSource["kind"];

/**
 * 필드 매핑(표 형태 출처만: CSV · JSONL · JSON 배열 · Parquet · HF). 값은 `{컬럼}` 템플릿이다(`{question}\n{answer}` 처럼 섞어 쓸 수 있다).
 * 빈 문자열: title → 원본 ID 또는 문서 경로, embedText → body 와 같음, sourceId → 행 번호.
 * 마크다운 · 텍스트 · PDF · DOCX 는 매핑이 없다(null): 제목 = 첫 제목 또는 파일 경로.
 */
export type DatasetMapping = { title: string; body: string; embedText: string; sourceId: string };

/** 청킹용 토크나이저: 내장 Qwen3.5 BPE(임베딩 모델과 다르면 근사치) 또는 임베딩 모델의 `tokenizer.json`(HF 에서 받음, gated 는 토큰 필요). */
export type DatasetTokenizer = { kind: "builtin" } | { kind: "huggingface"; model: string };

/** 의미 청킹 설정(semantic 방식). 필드는 `chunking` 패키지의 SemanticOptions 와 같다. */
export type DatasetSemanticChunking = {
  /** 이웃 문장 거리의 분위수(50~99). 이 분위수 이상인 거리에서 나눈다. 출발값 95(상위 5%). */
  breakpointPercentile: number;
  /** 문장 벡터에 앞뒤로 붙이는 문장 수(0~3). 출발값 1. */
  windowSentences: number;
};

/**
 * 청킹 설정. 필드는 `chunking` 패키지의 ChunkOptions 와 같다(reservedTokens 는 문서 접두 문구로 서버가 계산한다).
 * recursive · markdown 은 청크 시작 · 끝을 문장 단위 경계에 둔다(모델 호출 없음). token 은 고정 창이라 문장이 잘릴 수 있다.
 * semantic 은 문장마다 임베딩 호출이 추가된다(데이터셋의 임베딩 모델). semantic 은 생략 가능: 없으면 출발값(datasetSemanticDefaults).
 * 이 필드가 없는 옛 설정도 그대로 읽힌다.
 */
export type DatasetChunking = {
  method: "none" | "token" | "recursive" | "markdown" | "semantic";
  maxTokens: number;
  overlapTokens: number;
  minTokens: number;
  headingPrefix: boolean;
  stripFrontMatter: boolean;
  tokenizer: DatasetTokenizer;
  semantic?: DatasetSemanticChunking;
};

/**
 * 임베딩 설정. 서버는 AI 서버 설정의 임베딩 서버 하나를 쓰고 모델은 데이터셋마다 고른다(질의도 `model.pinned()` 로 같은 모델).
 * dimensions 는 시험 임베딩으로 잰 원본 차원(재기 전 null). mrlDimensions 는 null(사용 안 함) 또는 원본 이하 ≤ 2,000.
 * 원본이 2,000 을 넘으면 MRL 이 필요하다(HNSW 한도). 접두 문구는 적재(document)와 질의(query)에 같은 값을 쓴다.
 * inputLimit: 임베딩 모델 입력 한도(토큰). 주면 청크 + 문서 접두가 이를 넘지 않는지 검사한다.
 */
export type DatasetEmbedding = {
  model: string;
  dimensions: number | null;
  mrlDimensions: number | null;
  documentPrefix: string;
  queryPrefix: string;
  inputLimit: number | null;
};

/** 빌드 상한(설정 가능, 출발값은 defaults.ts). */
export type DatasetLimits = { maxFileBytes: number; maxChunks: number; maxFolderFiles: number };

/**
 * 데이터셋의 검색 준비 상태(조사원 목록 · 라우팅 후보 판단에 쓴다).
 * ready: 활성 빌드가 있다(재빌드 중이어도 ready) · building: 활성 빌드 없이 빌드 중 · failed: 활성 빌드 없이 마지막 빌드 실패 · empty: 빌드한 적 없음.
 */
export type DatasetReadiness = "ready" | "building" | "failed" | "empty";

/**
 * 빌드 실패 코드. 출처 오류(서버 datasets/sources 의 SourceErrorCode)는 그 코드를 그대로 쓴다.
 * chunk-limit: 청크 상한 초과 · embedding: 임베딩 서버 호출 실패 · embedding-dimensions: 응답 차원이 데이터셋과 다름 ·
 * model-not-configured: 임베딩 서버 · 모델 미설정 · invalid-embedding: 차원 설정이 HNSW 한도 등에 맞지 않음 · tokenizer: 토크나이저를 받거나 만들 수 없음 ·
 * crash-loop: 같은 위치에서 프로세스가 거듭 죽어(메모리 부족 등) 재개를 멈춤 · dataset-deleted: 빌드 중 데이터셋이 지워짐 · internal: 그 밖(DB 오류 등).
 */
export type DatasetBuildErrorCode =
  | "invalid-request" | "invalid-path" | "not-found" | "not-a-directory" | "pgdata" | "outside-volume" | "invalid-name" | "unsupported-format"
  | "too-large" | "too-many-files" | "insufficient-storage" | "invalid-upload" | "not-fixed-shape" | "source-changed" | "no-documents"
  | "chunk-limit" | "embedding" | "embedding-dimensions" | "model-not-configured" | "invalid-embedding" | "tokenizer" | "crash-loop" | "dataset-deleted" | "internal";

export type DatasetBuildStatus = "queued" | "fetching" | "parsing" | "chunking" | "embedding" | "indexing" | "ready" | "failed" | "cancelled";

/** 빌드 단계별 개수. 「읽은 문서」 · 「만든 청크」 · 「저장한 벡터」를 따로 센다(받아들인 수가 아니라 실제로 끝난 수). */
export type DatasetBuildCounts = {
  documentsRead: number;
  chunksMade: number;
  vectorsStored: number;
  /** 다시 동기화에서 내용 해시 · 설정이 같아 이전 빌드의 벡터를 복사한 청크 수(vectorsStored 에 포함). */
  vectorsCopied: number;
  /** 형식 미지원 · 크기 초과 · 파싱 실패로 건너뛴 문서 수. */
  documentsSkipped: number;
};

/** 출처 revision: 같은 설정으로 같은 데이터를 다시 만들 수 있게 빌드에 남긴다. */
export type SourceRevision =
  | { kind: "huggingface"; sha: string; parquet: boolean; files: string[] }
  | { kind: "files"; files: { path: string; size: number; sha256: string }[] }
  | { kind: "table"; rows: number };

/** 빌드가 시작할 때 고정한 설정(데이터셋을 고쳐도 빌드 기록은 바뀌지 않는다). 토큰 · API 키는 넣지 않는다. */
export type DatasetBuildSnapshot = {
  source: DatasetSource;
  mapping: DatasetMapping | null;
  chunking: DatasetChunking;
  embedding: DatasetEmbedding;
  limits: DatasetLimits;
  /** 실제로 쓴 토크나이저 이름(근사치 여부 판단). */
  tokenizer: string;
};

export type DatasetBuild = {
  id: number;
  datasetId: number;
  status: DatasetBuildStatus;
  counts: DatasetBuildCounts;
  /** 예상 총 문서 수(모르면 null). 진행률 표시용. */
  expectedDocuments: number | null;
  /** 운영자용 설명(영어 자유 문장, 화면 문구가 아니다). 화면은 errorCode 를 리소스 키로 바꾼다. */
  error: string | null;
  /** 실패 원인 코드(failed 일 때). 취소 · 성공이면 null. */
  errorCode: DatasetBuildErrorCode | null;
  /** 이 빌드의 모델 호출 사용량(임베딩 · 차원 측정, 단계 꼬리표 dataset-build). 재개한 실행까지 합친다. 모델을 부르지 않았으면 null. */
  usage: RunUsage | null;
  snapshot: DatasetBuildSnapshot;
  revision: SourceRevision | null;
  /** 빌드 테이블 이름(`ds_u<데이터셋>_b<빌드>`). 테이블이 지워졌으면 null. */
  table: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
};

export type Dataset = {
  id: number;
  name: string;
  description: string;
  source: DatasetSource;
  mapping: DatasetMapping | null;
  chunking: DatasetChunking;
  embedding: DatasetEmbedding;
  limits: DatasetLimits;
  /** gated · 라이선스 있는 HF 데이터셋의 라이선스(적재 때 기록). */
  license: string | null;
  activeBuildId: number | null;
  /** 직전 활성 빌드(보존 1개). */
  previousBuildId: number | null;
  readiness: DatasetReadiness;
  /** 가장 최근 빌드(진행 중이면 그것). 없으면 null. */
  latestBuild: DatasetBuild | null;
  /** 이 데이터셋을 쓰는 조사원(참조 중이면 삭제를 막는다). */
  usedBy: { id: number; name: string }[];
  createdAt: string;
  updatedAt: string;
};

/** 데이터셋 조사원 설정(pgvector 타입, config.datasetId 가 있는 경우). 검색 옵션만 갖는다. */
export type DatasetResearcherConfig = {
  datasetId: number;
  topK: number;
  /** 문서당 청크 수(행 id 기준 중복 제거 뒤). 출발값 2. */
  perDoc?: number;
  /** 청크 관련도 기준(코사인). 새 데이터셋은 0 으로 시작해 시험 검색 점수를 보고 정한다. */
  minScore?: number;
  /** 식별자 문자열 검색. 생략하면 행 수가 임계(5,000) 이하일 때만 켠다. */
  identifierSearch?: boolean;
};

/** 옛 테이블 조사원 설정(pgvector 타입, config.table). 화면에서 컬럼 입력은 없지만 저장된 값은 그대로 보존하고 동작한다. */
export type TableResearcherConfig = {
  table: string;
  vectorColumn: string;
  textColumn: string;
  titleColumn?: string;
  reducedColumn?: string;
  reducedDim?: number;
  snippetChars?: number;
  minScore?: number;
  idColumn?: string;
  identifierSearch?: boolean;
  topK: number;
};
