import type {
  DatasetChunking,
  DatasetEmbedding,
  DatasetLimits,
  DatasetMapping,
  DatasetPreviewResponse,
  DatasetSourceKind,
  FolderSource,
  HuggingFaceSource,
  TableSource,
  UploadSource
} from "dualcontext_domain/common";

/**
 * 출처 탭마다의 입력. 탭을 바꿔도 다른 탭에 넣던 값이 사라지지 않게 따로 둔다.
 * 키: 출처 종류 · 범위: 데이터셋 영역 한 번의 편집 · 수명: 편집을 닫거나 다른 데이터셋을 열 때까지 · 상한: 4칸 고정 · 비우는 주체: blankDraft/draftFromDataset.
 */
export type SourceDrafts = {
  upload: UploadSource | null;
  huggingface: HuggingFaceSource | null;
  folder: FolderSource | null;
  table: TableSource | null;
};

/** 편집 중인 데이터셋. 저장하면 서버의 Dataset 으로 바뀌고 draftFromDataset 으로 다시 읽는다. */
export type DatasetDraft = {
  /** 저장된 데이터셋 id. 새 데이터셋이면 null. */
  id: number | null;
  name: string;
  description: string;
  /** 선택한 출처 탭. */
  kind: DatasetSourceKind;
  sources: SourceDrafts;
  /** 표 형태 출처만. 미리보기가 표 형태가 아니라고 하면 null 로 바뀐다. */
  mapping: DatasetMapping | null;
  chunking: DatasetChunking;
  embedding: DatasetEmbedding;
  limits: DatasetLimits;
  license: string | null;
};

/** 데이터셋 영역의 모드: view 고른 데이터셋 보기 · edit 저장된 데이터셋 편집 · new 새 데이터셋. */
export type SectionMode = "view" | "edit" | "new";

/** 저장 전에 막는 문제(화면이 리소스 키로 바꿔 보인다). 서버 검증이 정본이고 이것은 빠른 안내다. */
export type DraftProblem =
  | "name-required"
  | "source-required"
  | "mapping-body-required"
  | "chunk-max-invalid"
  | "chunk-overlap-invalid"
  | "chunk-min-invalid"
  | "chunk-semantic-invalid"
  | "embedding-model-required"
  | "embedding-dimensions-required"
  | "mrl-required"
  | "mrl-too-large";

/** 공유 미리보기 상태. 데이터 · 매핑 · 청킹 카드가 같은 응답 하나를 읽는다. */
export type PreviewState =
  | { status: "idle" }
  | { status: "loading"; data: DatasetPreviewResponse | null }
  | { status: "ready"; data: DatasetPreviewResponse }
  | { status: "failed"; data: DatasetPreviewResponse | null; error: unknown };
