import { adminPath } from "../../../../lib/project-path";

// 라우팅 작성 지원 관리 API 호출(계약: dualcontext_domain 의 authoring/api.ts). 취소가 필요한 호출(임베딩 단계 자동 재계산)을 위해
// lib/api 와 같은 규칙에 AbortSignal 을 더한 fetch 를 쓴다. 상점(store)은 이 객체를 주입받아 시험에서 모의 객체로 바꾼다.
import type {
  EmbeddingCheckRequest,
  EmbeddingCheckResponse,
  GenerateQueriesRequest,
  GenerateQueriesResponse,
  LintResponse,
  NeighborsResponse,
  OperationalStatsResponse,
  ProfileResponse,
  ResearcherDraft,
  RoutingCheck,
  RoutingCheckEstimate,
  RoutingCheckList,
  RoutingCheckRequest,
  RoutingFinding,
  RoutingFindingCreate,
  RoutingFindingList,
  RoutingFindingPatch,
  RoutingQuery,
  RoutingQueryCandidateList,
  RoutingQueryCreate,
  RoutingQueryImportRequest,
  RoutingQueryList,
  RoutingQueryPatch,
  RunLabelRequest,
  RunLabelResponse,
  SuggestRequest,
  SuggestResponse,
  FindingTargetKind,
  Researcher,
  ResearcherGroup,
  RouterInstance,
  RouterPreviewDraftRequest,
  RouterPreviewDraftResponse,
  RunUsage
} from "dualcontext_domain/common";

/** `POST /router/preview`(draft 포함) 응답 중 카드가 읽는 부분. */
export type DraftPreview = RouterPreviewDraftResponse & { parts: string[]; mode: string; selected: string[]; ms: number; usage?: RunUsage };

export type FetchInit = { method?: string; body?: unknown; signal?: AbortSignal };
export type Fetcher = <T>(path: string, init?: FetchInit) => Promise<T>;

/** /api/admin 호출. 실패하면 상태와 본문을 담아 던진다. 취소되면 fetch 의 AbortError 를 그대로 던진다. */
export const http: Fetcher = async <T>(path: string, init: FetchInit = {}): Promise<T> => {
  const response = await fetch(adminPath(path), {
    method: init.method ?? "GET",
    headers: { "content-type": "application/json" },
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
    signal: init.signal
  });
  if (!response.ok) throw new Error(`${response.status} ${await response.text()}`);
  return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
};

/** 쿼리 문자열. 값이 undefined 인 항목은 뺀다. */
export function queryString(params: Record<string, string | number | undefined>): string {
  const pairs = Object.entries(params).filter(([, value]) => value !== undefined).map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(String(value))}`);
  return pairs.length > 0 ? `?${pairs.join("&")}` : "";
}

const post = (body: unknown, signal?: AbortSignal): FetchInit => ({ method: "POST", body, signal });

export function createAuthoringApi(fetcher: Fetcher = http) {
  return {
    researchers: () => fetcher<Researcher[]>("/researchers"),
    groups: () => fetcher<ResearcherGroup[]>("/researcher-groups"),
    routers: () => fetcher<RouterInstance[]>("/routers"),
    /** 단일 질의 라우팅 미리보기(초안 포함). 자료 수집 · 프로시저 라우팅은 하지 않는다. */
    preview: (query: string, draft: ResearcherDraft) => fetcher<DraftPreview>("/router/preview", post({ query, draft, procedures: false } satisfies { query: string } & RouterPreviewDraftRequest & { procedures: boolean })),
    // E: 점검 · 질의 · 분석 기록
    lint: (draft: ResearcherDraft, signal?: AbortSignal) => fetcher<LintResponse>("/authoring/lint", post({ draft }, signal)),
    embeddingCheck: (request: EmbeddingCheckRequest, signal?: AbortSignal) => fetcher<EmbeddingCheckResponse>("/authoring/embedding-check", post(request, signal)),
    estimate: (request: RoutingCheckRequest) => fetcher<RoutingCheckEstimate>("/authoring/checks/estimate", post(request)),
    startCheck: (request: RoutingCheckRequest) => fetcher<RoutingCheck>("/authoring/checks", post(request)),
    getCheck: (id: number, signal?: AbortSignal) => fetcher<RoutingCheck>(`/authoring/checks/${id}`, { signal }),
    listChecks: (researcherId: number) => fetcher<RoutingCheckList>(`/authoring/checks${queryString({ researcherId })}`),
    cancelCheck: (id: number) => fetcher<RoutingCheck | undefined>(`/authoring/checks/${id}/cancel`, post({})),
    rerunCheck: (id: number) => fetcher<RoutingCheck>(`/authoring/checks/${id}/rerun`, post({})),
    listQueries: (researcherId: number | "common") => fetcher<RoutingQueryList>(`/routing-queries${queryString({ researcherId })}`),
    createQueries: (body: RoutingQueryCreate) => fetcher<RoutingQueryList>("/routing-queries", post(body)),
    updateQuery: (id: number, patch: RoutingQueryPatch) => fetcher<RoutingQuery>(`/routing-queries/${id}`, { method: "PUT", body: patch }),
    deleteQuery: (id: number) => fetcher<void>(`/routing-queries/${id}`, { method: "DELETE" }),
    importQueries: (request: RoutingQueryImportRequest) => fetcher<RoutingQueryList>("/routing-queries/import", post(request)),
    candidates: (researcherId: number | null, limit: number) => fetcher<RoutingQueryCandidateList>(`/routing-queries/candidates${queryString({ researcherId: researcherId ?? undefined, limit })}`),
    labelFromRun: (request: RunLabelRequest) => fetcher<RunLabelResponse>("/routing-queries/from-run", post(request)),
    listFindings: (targetKind: FindingTargetKind, targetId: number) => fetcher<RoutingFindingList>(`/routing-findings${queryString({ targetKind, targetId })}`),
    deleteFinding: (id: number) => fetcher<void>(`/routing-findings/${id}`, { method: "DELETE" }),
    createFinding: (body: RoutingFindingCreate) => fetcher<RoutingFinding>("/routing-findings", post(body)),
    updateFinding: (id: number, patch: RoutingFindingPatch) => fetcher<RoutingFinding>(`/routing-findings/${id}`, { method: "PUT", body: patch }),
    // F: 프로필 · 제안 · 생성 · 통계
    profile: (draft: ResearcherDraft) => fetcher<ProfileResponse>("/authoring/profile", post({ draft })),
    neighbors: (draft: ResearcherDraft) => fetcher<NeighborsResponse>("/authoring/neighbors", post({ draft })),
    suggest: (request: SuggestRequest) => fetcher<SuggestResponse>("/authoring/suggest", post(request)),
    generate: (request: GenerateQueriesRequest) => fetcher<GenerateQueriesResponse>("/authoring/queries/generate", post(request)),
    stats: (researcherId: number, runs?: number) => fetcher<OperationalStatsResponse>(`/authoring/stats${queryString({ researcherId, runs })}`)
  };
}

export type AuthoringApi = ReturnType<typeof createAuthoringApi>;

/** 취소로 끝난 호출인지(결과를 버린다). */
export function isAbort(error: unknown): boolean {
  return error instanceof Error && error.name === "AbortError";
}

/** 점검 대기열이 찼다는 응답(429 {error:"check-queue-full"})인가. http 가 던지는 오류 글은 "<상태> <본문>" 이다. */
export function isQueueFull(error: unknown): boolean {
  return error instanceof Error && error.message.startsWith("429 ") && error.message.includes("check-queue-full");
}
