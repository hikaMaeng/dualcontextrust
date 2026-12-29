import { adminPath } from "../../../lib/project-path";

import type {
  Dataset,
  DatasetBuild,
  DatasetBuildRequest,
  DatasetFolderListing,
  DatasetInput,
  DatasetPreviewRequest,
  DatasetPreviewResponse,
  DatasetProbeRequest,
  DatasetProbeResponse,
  DatasetSearchRequest,
  DatasetSearchResponse,
  DatasetTableInfo,
  DatasetUploadResponse,
  HfSearchResponse,
  HfSplitsResponse
} from "dualcontext_domain/common";

/**
 * 데이터셋 화면의 관리 API 호출(/api/admin 아래). 계약: dualcontext_domain 의 dataset/api.ts · huggingface/index.ts.
 * 실패는 상태 코드와 본문을 담은 ApiFailure 로 던진다(409 의 usedBy · 413 같은 경우를 화면이 구분한다).
 */
export class ApiFailure extends Error {
  constructor(
    readonly status: number,
    readonly body: unknown
  ) {
    super(`${status} ${typeof body === "string" ? body : JSON.stringify(body)}`);
  }
}

async function call<T>(path: string, init: { method?: string; body?: unknown; raw?: Blob; signal?: AbortSignal } = {}): Promise<T> {
  const response = await fetch(adminPath(path), {
    method: init.method ?? "GET",
    headers: { "content-type": init.raw !== undefined ? "application/octet-stream" : "application/json" },
    body: init.raw ?? (init.body === undefined ? undefined : JSON.stringify(init.body)),
    signal: init.signal
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = text;
    try {
      body = JSON.parse(text);
    } catch {
      // 본문이 JSON 이 아니면 글 그대로 둔다.
    }
    throw new ApiFailure(response.status, body);
  }
  return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

const query = (params: Record<string, string | number | undefined>) =>
  new URLSearchParams(Object.entries(params).filter((entry): entry is [string, string | number] => entry[1] !== undefined).map(([key, value]) => [key, String(value)])).toString();

export const datasetsApi = {
  list: () => call<Dataset[]>("/datasets"),
  get: (id: number) => call<Dataset>(`/datasets/${id}`),
  create: (input: DatasetInput) => call<Dataset>("/datasets", { method: "POST", body: input }),
  update: (id: number, input: DatasetInput) => call<Dataset>(`/datasets/${id}`, { method: "PUT", body: input }),
  remove: (id: number) => call<void>(`/datasets/${id}`, { method: "DELETE" }),
  probe: (request: DatasetProbeRequest) => call<DatasetProbeResponse>("/datasets/probe", { method: "POST", body: request }),
  preview: (request: DatasetPreviewRequest, signal?: AbortSignal) => call<DatasetPreviewResponse>("/datasets/preview", { method: "POST", body: request, signal }),
  startBuild: (id: number, request: DatasetBuildRequest) => call<DatasetBuild>(`/datasets/${id}/builds`, { method: "POST", body: request }),
  listBuilds: (id: number, limit = 10) => call<DatasetBuild[]>(`/datasets/${id}/builds?${query({ limit })}`),
  getBuild: (id: number, buildId: number, signal?: AbortSignal) => call<DatasetBuild>(`/datasets/${id}/builds/${buildId}`, { signal }),
  cancelBuild: (id: number, buildId: number) => call<DatasetBuild>(`/datasets/${id}/builds/${buildId}/cancel`, { method: "POST" }),
  search: (id: number, request: DatasetSearchRequest) => call<DatasetSearchResponse>(`/datasets/${id}/search`, { method: "POST", body: request }),
  tables: () => call<DatasetTableInfo[]>("/dataset-tables"),
  folders: (path: string) => call<DatasetFolderListing>(`/dataset-folders?${query({ path })}`),
  /** 파일 하나를 원시 본문으로 올린다. uploadId 가 있으면 같은 업로드에 더한다. */
  upload: (file: Blob, name: string, uploadId?: string) => call<DatasetUploadResponse>(`/dataset-uploads?${query({ name, uploadId })}`, { method: "PUT", raw: file }),
  /** 업로드의 파일 하나를 서버에서 지운다(마지막 파일이면 업로드도). 데이터셋이 그 업로드를 가리키면 409 upload-in-use. */
  deleteUploadFile: (uploadId: string, name: string) => call<void>(`/dataset-uploads/${encodeURIComponent(uploadId)}/files/${encodeURIComponent(name)}`, { method: "DELETE" }),
  hfSearch: (q: string, signal?: AbortSignal) => call<HfSearchResponse>(`/hf/search?${query({ q, limit: 20 })}`, { signal }),
  /** revision 을 주면 그 commit 기준의 분할(데이터셋에 고정한 revision). */
  hfSplits: (dataset: string, revision?: string) => call<HfSplitsResponse>(`/hf/splits?${query({ dataset, revision })}`),
  embeddingModels: () => call<{ models: string[] }>("/ai-server/models?kind=embedding")
};

/** 업로드 지우기의 409 upload-in-use(저장된 데이터셋이 그 업로드를 가리킨다)인가. */
export function isUploadInUse(error: unknown): boolean {
  return error instanceof ApiFailure && error.status === 409 && (error.body as { code?: unknown } | null)?.code === "upload-in-use";
}

/** 409 응답의 usedBy(참조 중인 조사원). 다른 실패면 null. */
export function usedByOf(error: unknown): { id: number; name: string }[] | null {
  if (!(error instanceof ApiFailure) || error.status !== 409) return null;
  const body = error.body as { usedBy?: unknown };
  return Array.isArray(body?.usedBy) ? (body.usedBy as { id: number; name: string }[]) : null;
}
