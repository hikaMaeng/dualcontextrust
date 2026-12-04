import type { DatasetChunking, DatasetEmbedding, DatasetLimits, DatasetMapping, DatasetSemanticChunking } from "./types.js";

// 출발값(설계 문서의 기본값). 측정값이 아니다: 바꾸면 docs/dataset-design.md 와 함께 고친다.

export const datasetLimitDefaults: DatasetLimits = { maxFileBytes: 100 * 1024 * 1024, maxChunks: 200_000, maxFolderFiles: 20_000 };

export const datasetChunkingDefaults: DatasetChunking = {
  method: "recursive",
  maxTokens: 512,
  overlapTokens: 64,
  minTokens: 0,
  headingPrefix: true,
  stripFrontMatter: true,
  tokenizer: { kind: "builtin" }
};

/**
 * 의미 청킹 출발값(측정값 아님). datasetChunkingDefaults 에는 넣지 않는다: 옛 설정과 JSON 이 같아야 이전 빌드 벡터를 재사용한다.
 * 범위: 분위수 50~99, 창 0~3(chunking 패키지 semanticLimits 와 같다).
 */
export const datasetSemanticDefaults: DatasetSemanticChunking = { breakpointPercentile: 95, windowSentences: 1 };
export const datasetSemanticLimits = { percentile: { min: 50, max: 99 }, window: { min: 0, max: 3 } } as const;

export const datasetEmbeddingDefaults: DatasetEmbedding = { model: "", dimensions: null, mrlDimensions: null, documentPrefix: "", queryPrefix: "", inputLimit: null };

export const emptyDatasetMapping: DatasetMapping = { title: "", body: "", embedText: "", sourceId: "" };

/** pgvector HNSW 가 인덱싱하는 `vector` 최대 차원. MRL 차원은 이하여야 하고, 원본이 넘으면 MRL 이 필요하다. */
export const maxIndexedDimensions = 2000;

/** 데이터셋 조사원 검색 출발값. */
export const datasetSearchDefaults = { topK: 3, perDoc: 2, minScore: 0, identifierRowThreshold: 5000, candidateFactor: 8 };

/** 빌드 테이블 보존: 활성 + 직전 1개. */
export const retainedBuildTables = 2;
