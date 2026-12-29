import type {
  Dataset,
  DatasetBuild,
  DatasetInput,
  DatasetPreviewRequest,
  DatasetPreviewResponse,
  DatasetReadiness,
  DatasetSource,
  DatasetSourceKind,
  DatasetTableInfo
} from "dualcontext_domain/common";
import { datasetChunkingDefaults, datasetEmbeddingDefaults, datasetLimitDefaults, datasetSemanticLimits, emptyDatasetMapping, maxIndexedDimensions } from "dualcontext_domain/common";
import type { DatasetDraft, DraftProblem, SourceDrafts } from "./types";

export type { DatasetDraft, DraftProblem, PreviewState, SectionMode, SourceDrafts } from "./types";

// 데이터셋 편집 초안의 순수 함수. 화면 문구는 만들지 않는다(문제 코드만 돌려준다).

const emptySources: SourceDrafts = { upload: null, huggingface: null, folder: null, table: null };

/** 새 데이터셋 초안. 기본값은 도메인 defaults(출발값)를 복사한다. */
export function blankDraft(): DatasetDraft {
  return {
    id: null,
    name: "",
    description: "",
    kind: "upload",
    sources: { ...emptySources },
    mapping: null,
    chunking: { ...datasetChunkingDefaults, tokenizer: { ...datasetChunkingDefaults.tokenizer } },
    embedding: { ...datasetEmbeddingDefaults },
    limits: { ...datasetLimitDefaults },
    license: null
  };
}

/** 저장된 데이터셋을 편집 초안으로 읽는다. 출처는 그 종류의 탭에 들어간다. */
export function draftFromDataset(dataset: Dataset): DatasetDraft {
  return {
    id: dataset.id,
    name: dataset.name,
    description: dataset.description,
    kind: dataset.source.kind,
    sources: { ...emptySources, [dataset.source.kind]: dataset.source },
    mapping: dataset.mapping,
    chunking: { ...dataset.chunking },
    embedding: { ...dataset.embedding },
    limits: { ...dataset.limits },
    license: dataset.license
  };
}

/** 출처가 미리보기 · 저장을 할 만큼 채워졌는가. */
export function sourceComplete(source: DatasetSource | null): boolean {
  if (source === null) return false;
  switch (source.kind) {
    case "upload":
      return source.uploadId !== "" && source.files.length > 0;
    case "huggingface":
      return /^[^/\s]+\/[^/\s]+$/.test(source.repo) && source.config !== "" && source.split !== "";
    case "folder":
      return source.path.trim() !== "";
    case "table":
      return source.table !== "";
  }
}

/** 선택한 탭의 출처. 채워지지 않았으면 null. */
export function activeSource(draft: DatasetDraft): DatasetSource | null {
  const source = draft.sources[draft.kind];
  return sourceComplete(source) ? source : null;
}

/** 출처의 정체(이것이 바뀌면 열 구성이 달라질 수 있어 매핑을 다시 추정한다). */
export function sourceIdentity(source: DatasetSource | null): string {
  if (source === null) return "";
  switch (source.kind) {
    case "upload":
      return `upload:${source.uploadId}:${source.files.join("|")}`;
    case "huggingface":
      return `huggingface:${source.repo}:${source.config}:${source.split}`;
    case "folder":
      return `folder:${source.path}`;
    case "table":
      return `table:${source.table}`;
  }
}

/** 출처 탭을 바꾼다. 출처가 달라지므로 매핑은 다시 추정한다. */
export function withKind(draft: DatasetDraft, kind: DatasetSourceKind): DatasetDraft {
  if (draft.kind === kind) return draft;
  return { ...draft, kind, mapping: null };
}

/** 출처 하나를 고친다. 정체가 바뀌면 매핑을 비운다(다음 미리보기의 자동 추정을 받는다). */
export function withSource(draft: DatasetDraft, source: DatasetSource): DatasetDraft {
  const before = sourceIdentity(draft.sources[source.kind]);
  const sources = { ...draft.sources, [source.kind]: source } as SourceDrafts;
  const reset = draft.kind === source.kind && before !== sourceIdentity(source);
  return { ...draft, sources, mapping: reset ? null : draft.mapping };
}

/** 기존 테이블 출처: 차원은 DB 값(원본 · MRL)을 그대로 쓴다. 모델만 사용자가 선언한다. */
export function withTable(draft: DatasetDraft, info: DatasetTableInfo): DatasetDraft {
  const next = withSource(draft, { kind: "table", table: info.table });
  return { ...next, embedding: { ...next.embedding, dimensions: info.dimensions, mrlDimensions: info.mrlDimensions } };
}

/** 저장 · 미리보기 없이 청킹을 건너뛰는 출처(이미 벡터가 있는 기존 테이블). */
export function usesChunking(kind: DatasetSourceKind): boolean {
  return kind !== "table";
}

/** 미리보기 요청. 출처가 채워지지 않았으면 null. 기존 테이블은 청킹 표본을 만들지 않는다. */
export function previewRequest(draft: DatasetDraft, limit = 20): DatasetPreviewRequest | null {
  const source = activeSource(draft);
  if (source === null) return null;
  return {
    source,
    ...(draft.mapping !== null ? { mapping: draft.mapping } : {}),
    ...(usesChunking(draft.kind) ? { chunking: draft.chunking } : {}),
    embedding: { documentPrefix: draft.embedding.documentPrefix, inputLimit: draft.embedding.inputLimit },
    limit
  };
}

/**
 * 미리보기 결과를 초안에 반영한다: 표 형태가 아니면 매핑을 없애고, 표 형태인데 매핑이 없으면 자동 추정을 받는다.
 * 바뀔 것이 없으면 같은 객체를 돌려준다(상태 갱신이 다시 미리보기를 부르지 않게).
 */
export function adoptPreview(draft: DatasetDraft, preview: DatasetPreviewResponse): DatasetDraft {
  if (!preview.tabular) return draft.mapping === null ? draft : { ...draft, mapping: null };
  if (draft.mapping !== null) return draft;
  return { ...draft, mapping: preview.suggestedMapping ?? { ...emptyDatasetMapping } };
}

/** 저장 본문. 출처가 채워지지 않았으면 null. */
export function toInput(draft: DatasetDraft): DatasetInput | null {
  const source = activeSource(draft);
  if (source === null) return null;
  return {
    name: draft.name.trim(),
    description: draft.description.trim(),
    source,
    mapping: draft.mapping,
    chunking: draft.chunking,
    embedding: draft.embedding,
    limits: draft.limits,
    license: draft.license
  };
}

/** 저장된 데이터셋과 비교해 고친 것이 있는가. 새 데이터셋은 늘 true. */
export function isDirty(draft: DatasetDraft, saved: Dataset | null): boolean {
  if (saved === null || draft.id === null) return true;
  const input = toInput(draft);
  if (input === null) return true;
  const current: DatasetInput = {
    name: saved.name,
    description: saved.description,
    source: saved.source,
    mapping: saved.mapping,
    chunking: saved.chunking,
    embedding: saved.embedding,
    limits: saved.limits,
    license: saved.license
  };
  return stable(input) !== stable(current);
}

/** 키 순서와 무관한 비교용 직렬화. */
function stable(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) =>
    item !== null && typeof item === "object" && !Array.isArray(item)
      ? Object.fromEntries(Object.entries(item as Record<string, unknown>).sort(([a], [b]) => a.localeCompare(b)))
      : item
  );
}

/** 청킹 설정의 문제. 서버의 chunkOptionsProblem 이 정본이다. */
export function chunkingProblems(draft: DatasetDraft): DraftProblem[] {
  if (!usesChunking(draft.kind)) return [];
  const { maxTokens, overlapTokens, minTokens, method } = draft.chunking;
  const problems: DraftProblem[] = [];
  if (!Number.isInteger(maxTokens) || maxTokens < 1) problems.push("chunk-max-invalid");
  if (method !== "none" && (!Number.isInteger(overlapTokens) || overlapTokens < 0 || overlapTokens >= maxTokens)) problems.push("chunk-overlap-invalid");
  if (!Number.isInteger(minTokens) || minTokens < 0 || minTokens >= maxTokens) problems.push("chunk-min-invalid");
  if (method === "semantic" && draft.chunking.semantic !== undefined) {
    const { breakpointPercentile, windowSentences } = draft.chunking.semantic;
    const { percentile, window } = datasetSemanticLimits;
    const within = (value: number, range: { min: number; max: number }) => Number.isInteger(value) && value >= range.min && value <= range.max;
    if (!within(breakpointPercentile, percentile) || !within(windowSentences, window)) problems.push("chunk-semantic-invalid");
  }
  return problems;
}

/** 임베딩 설정의 문제: 모델 · 측정한 원본 차원 · MRL 한도(HNSW 2,000). */
export function embeddingProblems(draft: DatasetDraft): DraftProblem[] {
  const { model, dimensions, mrlDimensions } = draft.embedding;
  const problems: DraftProblem[] = [];
  if (model.trim() === "") problems.push("embedding-model-required");
  if (dimensions === null) problems.push("embedding-dimensions-required");
  if (dimensions !== null && dimensions > maxIndexedDimensions && mrlDimensions === null) problems.push("mrl-required");
  if (mrlDimensions !== null && (mrlDimensions > maxIndexedDimensions || (dimensions !== null && mrlDimensions > dimensions))) problems.push("mrl-too-large");
  return problems;
}

/**
 * 저장을 막는 문제 전부. tabular 는 마지막 미리보기의 표 형태 여부(모르면 null: 매핑 검사를 미룬다).
 */
export function draftProblems(draft: DatasetDraft, tabular: boolean | null): DraftProblem[] {
  const problems: DraftProblem[] = [];
  if (draft.name.trim() === "") problems.push("name-required");
  if (activeSource(draft) === null) problems.push("source-required");
  if (tabular === true && (draft.mapping === null || draft.mapping.body.trim() === "")) problems.push("mapping-body-required");
  return [...problems, ...chunkingProblems(draft), ...embeddingProblems(draft)];
}

/**
 * 새 빌드 상태를 받은 데이터셋의 준비 상태(서버가 다시 읽어 주기 전의 화면 값). 서버 규칙(datasets/model 의 readinessFrom)과 같다.
 * 성공한 빌드: 벡터가 하나라도 있으면 ready, 0개면 empty. 그 밖에는 이미 ready(행 있는 활성 빌드)면 재빌드 중에도 ready,
 * 아니면 진행 중 → building, 실패 → failed, 취소 → empty.
 */
export function readinessAfter(dataset: Dataset, build: DatasetBuild): DatasetReadiness {
  if (build.status === "ready") return build.counts.vectorsStored + build.counts.vectorsCopied > 0 ? "ready" : "empty";
  if (dataset.readiness === "ready") return "ready";
  if (build.status === "failed") return "failed";
  if (build.status === "cancelled") return "empty";
  return "building";
}

/** 목록의 데이터셋에 빌드 상태를 반영한다(latestBuild · readiness). */
export function withBuild(list: Dataset[], build: DatasetBuild): Dataset[] {
  const current = list.find(item => item.id === build.datasetId);
  if (!current || current.latestBuild === build || (current.latestBuild && current.latestBuild.id > build.id)) return list;
  return list.map((item) => (item.id === build.datasetId ? { ...item, latestBuild: build, readiness: readinessAfter(item, build) } : item));
}

/** 저장 응답을 초안으로 다시 읽되 다른 출처 탭의 입력은 남긴다. */
export function draftAfterSave(current: DatasetDraft, saved: Dataset): DatasetDraft {
  const next = draftFromDataset(saved);
  return { ...next, sources: { ...current.sources, [saved.source.kind]: saved.source } as SourceDrafts };
}

/** 목록에 저장된 데이터셋을 넣거나 바꾼다(이름 순 유지). */
export function upsertDataset(list: Dataset[], saved: Dataset): Dataset[] {
  const rest = list.filter((item) => item.id !== saved.id);
  return [...rest, saved].sort((a, b) => a.name.localeCompare(b.name));
}
