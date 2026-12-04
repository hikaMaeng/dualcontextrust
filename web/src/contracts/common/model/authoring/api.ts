// 라우팅 작성 지원 관리 API 계약(/api/admin 아래). 경로 표: apps/dualcontext/docs/api.md#라우팅-작성-지원
import type { RunUsage } from "../usage/index.js";
import type {
  DataProfile,
  DraftSuggestion,
  ImprovementSuggestion,
  LintResult,
  NeighborComparison,
  ResearcherDraft,
  RoutingCheck,
  RoutingCheckResult,
  RoutingCheckStage,
  RoutingExpectation,
  RoutingFinding,
  RoutingFindingInput,
  RoutingQuery,
  RoutingQueryCandidate,
  RoutingQueryInput,
  RoutingQueryPurpose,
  ResearcherOperationalStats
} from "./types.js";

// ── E: server/admin/authoring ────────────────────────────────────

/** `POST /authoring/lint` — 정적 검사(저장 때 경고). */
export type LintRequest = { draft: ResearcherDraft };
export type LintResponse = LintResult;

/**
 * `POST /authoring/embedding-check` — 임베딩 단계만 동기로 계산한다(글을 고칠 때마다 다시 부른다). 저장 값 · 임베딩 캐시 불변.
 * queries 가 없으면 대상 조사원(draft.id)의 저장된 세트를 쓴다.
 */
export type EmbeddingCheckRequest = { draft: ResearcherDraft; queries?: RoutingQueryInput[] };
export type EmbeddingCheckResponse = RoutingCheckResult & { ms: number };

/**
 * `POST /authoring/checks` — LLM · 수집 단계까지 도는 점검 작업을 시작한다(202, RoutingCheck queued). 진행: `GET /authoring/checks/:id`.
 * `POST /authoring/checks/:id/cancel` — 취소(202). `GET /authoring/checks?researcherId=` — 최근 기록(조사원당 최근 N개, stale 포함).
 * `POST /authoring/checks/:id/rerun` — 같은 세트 · 지금 설정으로 다시 돌린다(202, 새 RoutingCheck).
 */
export type RoutingCheckRequest = {
  draft: ResearcherDraft;
  queries?: RoutingQueryInput[];
  stages: RoutingCheckStage[];
  /** LLM 반복 횟수(비결정적 판정). 1..5, 기본 1. */
  repeats?: number;
  /** 초안 없이 같은 세트를 돌려 「다른 조사원이 잃은 질의」를 계산한다. 기본 true. */
  compareBaseline?: boolean;
};
export type RoutingCheckList = RoutingCheck[];
/** `POST /authoring/checks/estimate` — 시작 전 예상 호출 수(임베딩 · 채팅). */
export type RoutingCheckEstimate = { embeddingCalls: number; chatCalls: number; queries: number };

/** `GET /routing-queries?researcherId=<id>|common` — 저장된 점검 질의. `POST /routing-queries` 본문은 하나 또는 여러 개, 응답은 만든 것들. */
export type RoutingQueryCreate = RoutingQueryInput | RoutingQueryInput[];
export type RoutingQueryList = RoutingQuery[];
/** `PUT /routing-queries/:id` 본문(부분 수정). `DELETE /routing-queries/:id` 는 204. */
export type RoutingQueryPatch = Partial<Pick<RoutingQuery, "text" | "purpose" | "expect" | "expectedOthers">>;
/** `POST /routing-queries/import` — 평가 세트(JSON) 가져오기. */
export type RoutingQueryImportRequest = { researcherId: number | null; set: string; items: { text: string; expect: RoutingExpectation; purpose?: RoutingQueryPurpose; expectedOthers?: number[] }[] };
/** `GET /routing-queries/candidates?researcherId=&limit=` — 실행 로그의 질의 후보. */
export type RoutingQueryCandidateList = RoutingQueryCandidate[];
/** `POST /routing-queries/from-run` — 실행 로그 라우팅 표의 「골랐어야 함 / 고르지 말았어야 함」 라벨을 평가 질의로 저장(질의 글 복사). */
export type RunLabelRequest = { runId: number; researcherId: number; expect: RoutingExpectation; purpose?: RoutingQueryPurpose; query?: string };
export type RunLabelResponse = RoutingQuery;

/** `GET /routing-findings?targetKind=&targetId=&status=` · `POST /routing-findings` · `PUT /routing-findings/:id` · `DELETE /routing-findings/:id`(204). 에이전트 세션 · 스크립트도 이 API 로 올린다. */
export type RoutingFindingList = RoutingFinding[];
export type RoutingFindingCreate = RoutingFindingInput;
export type RoutingFindingPatch = Partial<Pick<RoutingFinding, "observation" | "evidence" | "status" | "author">>;

/**
 * `POST /router/preview` 확장(기존 요청 필드 query · config · routers · procedures 유지). draft 를 주면 그 초안을 저장된 조사원 대신(또는 새로) 후보에 넣고,
 * 응답에 질의 · 하위 질문별 후보 점수 · 순위 · 탈락 이유(candidates)를 더한다. 초안 임베딩은 메모리에서만 계산한다.
 */
export type RouterPreviewDraftRequest = { draft?: ResearcherDraft };
export type RouterPreviewCandidate = { name: string; draft: boolean; score: number | null; rank: number | null; passed: boolean; reason: string | null };
export type RouterPreviewDraftResponse = { candidates: { asked: string; group: string; items: RouterPreviewCandidate[] }[] };

// ── F: server/admin/authoring-assist ─────────────────────────────

/** `POST /authoring/profile` — 데이터 프로필(표본: 청크 · 제목과 장 · 심볼과 README). */
export type ProfileRequest = { draft: ResearcherDraft; sampleSize?: number };
export type ProfileResponse = DataProfile & { usage?: RunUsage };

/** `POST /authoring/neighbors` — 같은 그룹 이웃 대조. */
export type NeighborsRequest = { draft: ResearcherDraft; limit?: number };
export type NeighborsResponse = NeighborComparison;

/**
 * `POST /authoring/suggest` — mode=draft: 설명 · 키워드 초안(프로필 · 그룹 라우터 프롬프트 · 열린 분석 기록 인용). mode=improve: 점검 결과(checkId)의
 * 조정용 질의만 보고 진단별 개선 제안. 모든 제안은 근거(evidence)를 갖는다.
 */
export type SuggestRequest = { mode: "draft" | "improve"; draft: ResearcherDraft; profile?: DataProfile; checkId?: number };
export type SuggestResponse = { drafts: DraftSuggestion[]; improvements: ImprovementSuggestion[]; usage?: RunUsage };

/** `POST /authoring/queries/generate` — 양성(표본 청크가 답하는 질문, 청크 id 기록) · 이웃 질의 생성. 저장하지 않는다(작성자가 고른 뒤 POST /routing-queries). */
export type GenerateQueriesRequest = { draft: ResearcherDraft; profile?: DataProfile; positive: number; neighbor: number; /** 확인용으로 떼어 둘 비율 0..1(기본 0.3). */ verifyShare?: number };
export type GenerateQueriesResponse = { queries: RoutingQueryInput[]; usage?: RunUsage };

/** `GET /authoring/stats?researcherId=&runs=<최근 N, 기본 200>` — 운영 통계. */
export type OperationalStatsResponse = ResearcherOperationalStats;
