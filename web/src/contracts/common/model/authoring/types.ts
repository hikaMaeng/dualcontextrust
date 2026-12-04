// 라우팅 작성 지원: 초안 → 점검 → 개선 → 저장 → 운영 피드백. 설계: apps/dualcontext/docs/routing-authoring-design.md
import type { ResearcherRoutingProfile, ResearcherType, SplitConfig, StageConfig } from "../index.js";
import type { RunUsage } from "../usage/index.js";

/**
 * 저장하지 않은 조사원 초안(폼 상태 그대로). id 가 있으면 그 조사원을 대신해 점검하고, null 이면 새 조사원으로 그룹 후보에 더한다.
 * 점검은 이 초안의 라우팅 임베딩을 메모리에서만 계산한다(조사원 행의 embedding 캐시를 쓰지 않는다).
 */
export type ResearcherDraft = {
  id: number | null;
  name: string;
  description: string;
  keywords: string[];
  type: ResearcherType;
  config: Record<string, unknown>;
  groupId: number;
  enabled: boolean;
  router: StageConfig | null;
  routing?: ResearcherRoutingProfile | null;
};

/** 근거 한 조각: 제안 · 생성 질의 · 프로필 항목이 어디서 왔는지. ref 는 출처 안의 식별자(청크 id, 문서 경로, 심볼, 기록 id). */
export type Evidence = { kind: "chunk" | "title" | "symbol" | "readme" | "finding" | "run"; ref: string; excerpt: string };

// ── 점검 질의(server/authoring/queries) ───────────────────────────

/** 질의 종류: 양성(생성) · 이웃(가까운 조사원 몫) · 무관(공통 부정) · 실제(실행 로그 후보) · 누적(평가 세트 가져오기) · 작성자 직접 · 로그 라벨. */
export type RoutingQueryKind = "positive" | "neighbor" | "unrelated" | "real" | "imported" | "manual" | "log";
/** 조정용(개선 제안이 본다) · 확인용(개선 제안이 보지 않는다. 나빠지면 표시). */
export type RoutingQueryPurpose = "tune" | "verify";
/** 이 질의에서 대상 조사원이 선택돼야 하는가(select) 아닌가(avoid). */
export type RoutingExpectation = "select" | "avoid";

export type RoutingQuerySource = {
  generator?: "llm" | "manual" | "import" | "log";
  /** 양성 생성 질의가 답하는 청크 · 문서. */
  evidence?: Evidence[];
  /** 로그 질의 · 로그 라벨의 실행 id(로그는 500건만 남으므로 질의 글은 복사해 둔다). */
  runId?: number;
  /** 계획 모드의 아이템 질의였는지(사용자 질의와 형태가 다르다). */
  planItem?: boolean;
  /** 가져온 평가 세트 이름(예: route-eval-set). */
  set?: string;
};

/**
 * 점검 질의 하나. researcherId 가 대상 조사원(null = 공통 세트, 예: 무관 질의).
 * expectedOthers: 이 질의를 맡아야 할 다른 조사원(이웃 질의). 「다른 조사원이 잃은 질의」 판정에 쓴다.
 */
export type RoutingQuery = {
  id: number;
  researcherId: number | null;
  text: string;
  kind: RoutingQueryKind;
  purpose: RoutingQueryPurpose;
  expect: RoutingExpectation;
  expectedOthers: number[];
  source: RoutingQuerySource;
  createdAt: string;
};
export type RoutingQueryInput = Omit<RoutingQuery, "id" | "createdAt">;

/** 실행 로그에서 올린 질의 후보(작성자가 라벨을 단다). 조사원 0개 · 자료 0개 · 기준값 근처를 우선한다. */
export type RoutingQueryCandidate = {
  runId: number;
  createdAt: string;
  query: string;
  reason: "no-researcher" | "no-material" | "near-threshold";
  /** near-threshold: 대상 조사원의 임베딩 점수와 기준값. */
  score?: number;
  threshold?: number;
  selected: string[];
  planItem: boolean;
};

// ── 점검(server/authoring/check) ─────────────────────────────────

export type RoutingCheckStage = "embedding" | "llm" | "collect";

/** 임베딩 단계 탈락 이유. 개별 라우터 조사원은 그룹 후보가 아니다. */
export type EmbeddingDropReason = "below-min-score" | "margin" | "top-k" | "not-candidate" | "individual-router";

/** 질의 하나에서 대상 조사원의 깔때기: 후보 → 임베딩 → LLM → 수집. 실행하지 않은 단계는 null. */
export type RoutingFunnel = {
  candidates: number;
  embedding: {
    score: number | null;
    rank: number | null;
    topScore: number | null;
    minScore: number;
    margin: number;
    topK: number;
    passed: boolean;
    reason: EmbeddingDropReason | null;
    /** 점수 상위 경쟁 조사원(최대 5). */
    competitors: { name: string; score: number }[];
  } | null;
  /** 반복 runs 번 중 선택된 횟수. 1 ≤ selected < runs 이면 판정이 갈린 것(split). */
  llm: { runs: number; selected: number; split: boolean; note?: string } | null;
  collect: { materials: number; topScore: number | null; error?: string } | null;
  /**
   * 하위 질문(질의 분해, 실제 라우팅과 같은 split 설정). 통째 질의 판정과 합집합으로 최종 선택을 정한다. 나눌 곳이 없으면 없다.
   * embedding 은 그 하위 질문에서 대상 조사원의 임베딩 판정(part 규칙: parts 단계만, partTopK 로 자름).
   */
  parts?: { asked: string; selected: boolean; embedding: { score: number | null; rank: number | null; passed: boolean; reason: EmbeddingDropReason | null } | null }[];
  /** LLM 질의 분해(split.method llm)인데 LLM 을 돌리지 않는 점검(임베딩만)이라 하위 질문을 판정하지 않았다. 통째 질의만의 결과다. */
  partsSkipped?: "llm-split";
};

export type RoutingCheckRow = {
  query: { id?: number; text: string; kind: RoutingQueryKind; purpose: RoutingQueryPurpose; expect: RoutingExpectation };
  /** 대상 조사원이 속한 그룹과 그 라우터(개별 라우터면 router 는 조사원 이름). */
  group: string;
  router: string;
  funnel: RoutingFunnel;
  /** 최종 선택 여부(실행한 마지막 라우팅 단계 기준). */
  selected: boolean;
  /** expect 와 맞았는지. */
  correct: boolean;
  /** 같은 질의에서 선택된 다른 조사원. */
  selectedOthers: string[];
  /**
   * 판정 불가: 갈래의 첫 단계가 LLM 인데 LLM 단계를 돌리지 않는 점검(임베딩만)이다. selected · correct 는 false 로 두고 지표 분모에서 뺀다.
   * 화면은 「LLM 단계가 필요」로 표시한다.
   */
  undecided?: "llm-required";
};

/** 지표. 비율의 분모는 해당 종류 질의 수이고, 분모가 0 이면 null. */
export type RoutingCheckMetrics = {
  queries: number;
  positiveSelectRate: number | null;
  neighborFalseRate: number | null;
  unrelatedFalseRate: number | null;
  /** 선택된 질의 중 자료가 1개 이상 온 비율(collect 단계를 돌린 경우). */
  materialReachRate: number | null;
  /** 초안 전에는 다른 조사원이 선택됐는데 초안 뒤에 빠진 질의(빼앗기 검사). */
  stolen: { query: string; from: string }[];
  /** 모든 양성 질의가 생성 질의뿐이면 true(화면에 「생성 질의 기준」). */
  generatedOnly: boolean;
  /** 판정 불가(undecided)로 분모에서 뺀 질의 수. queries 는 판정한 질의 수다. */
  undecided?: number;
};

/** 점검 기록에 남기는 설정: 같은 설정으로 다시 돌리고, 바뀌면 「오래됨」을 판정한다. */
export type RoutingCheckSnapshot = {
  draft: ResearcherDraft;
  group: { id: number; name: string };
  router: { id: number | null; name: string; stage: StageConfig };
  embeddingModel: string;
  chatModel: string;
  stages: RoutingCheckStage[];
  repeats: number;
  queries: RoutingCheckRow["query"][];
  /** 비교한 조사원(같은 그룹 후보) 이름. */
  compared: string[];
  /** 질의 분해 설정(실제 라우팅과 같은 것). 옛 기록에는 없다. */
  split?: SplitConfig;
  /** 「오래됨」 판정 키: 조사원 · 라우터 · 모델 설정의 해시. */
  fingerprint: string;
};

export type RoutingCheckStatus = "queued" | "running" | "done" | "failed" | "cancelled";

export type RoutingCheckResult = {
  rows: RoutingCheckRow[];
  /** 전체와 목적별(조정용 · 확인용) 지표. */
  metrics: { all: RoutingCheckMetrics; tune: RoutingCheckMetrics; verify: RoutingCheckMetrics };
  /** compareBaseline: 초안 없이(저장된 상태로) 같은 세트를 돌린 지표. */
  baseline: { all: RoutingCheckMetrics; tune: RoutingCheckMetrics; verify: RoutingCheckMetrics } | null;
  /** 판정 불가 행이 하나라도 있으면 그 이유(행의 undecided 와 같다). 화면은 「LLM 단계가 필요」로 표시하고 LLM 단계 점검을 권한다. */
  undecided?: "llm-required";
  /** 이 점검의 모델 사용량(토큰 장부, 단계 꼬리표 authoring). */
  usage?: RunUsage;
};

export type RoutingCheck = {
  id: number;
  researcherId: number | null;
  status: RoutingCheckStatus;
  progress: { done: number; total: number };
  snapshot: RoutingCheckSnapshot;
  result: RoutingCheckResult | null;
  error: string | null;
  /** 지금 설정의 fingerprint 와 다르면 true. */
  stale: boolean;
  createdAt: string;
  finishedAt: string | null;
};

// ── 정적 검사(server/authoring/lint) ─────────────────────────────

/** 저장 때 경고(차단 없음). 화면 문구는 코드별 리소스 키로 고른다. */
export type LintCode = "empty-description" | "short-description" | "catch-all" | "keyword-only-term" | "neighbor-too-similar" | "missing-router-name";
export type LintWarning = {
  code: LintCode;
  /** 문제 용어(만능 표현 · 키워드에만 있는 용어 · 누락 이름). */
  terms?: string[];
  neighbor?: { id: number; name: string; similarity: number };
  /** 설명 길이 · 기준 같은 수치. */
  value?: number;
  threshold?: number;
};
export type LintResult = { warnings: LintWarning[] };

// ── 분석 기록(server/authoring/findings) ──────────────────────────

export type FindingTargetKind = "researcher" | "group" | "router";
export type FindingStatus = "open" | "applied" | "disproved";
/** 분석 기록: 작성자에게 보이는 자료다. 설명을 자동으로 바꾸지 않고, 초안 프롬프트에는 지시가 아니라 인용으로 넣는다. */
export type RoutingFinding = {
  id: number;
  target: { kind: FindingTargetKind; id: number };
  observation: string;
  evidence: { runIds: number[]; queries: string[]; reports: string[] };
  /** 작성 시점의 설정(조사원 · 라우터 등) 스냅샷. */
  settings: Record<string, unknown> | null;
  author: string;
  status: FindingStatus;
  createdAt: string;
  updatedAt: string;
};
export type RoutingFindingInput = Omit<RoutingFinding, "id" | "createdAt" | "updatedAt">;

// ── 데이터 프로필 · 제안 · 생성(server/authoring/{profile,suggest,generate}) ──

/** 표본에서 뽑은 데이터 프로필. 웹 검색처럼 데이터가 없으면 skipped. */
export type DataProfile = {
  source: "chunks" | "titles" | "symbols" | "none";
  topics: { label: string; evidence: Evidence[] }[];
  terms: { term: string; count: number }[];
  titles: string[];
  languages: { code: string; share: number }[];
  period: { from: string; to: string } | null;
  samples: Evidence[];
  skipped: "no-data" | "unsupported-type" | null;
};

/** 같은 그룹에서 설명 임베딩이 가까운 조사원과 겹치는 · 고유한 주제. */
export type NeighborComparison = {
  neighbors: { id: number; name: string; similarity: number; shared: string[]; onlyNeighbor: string[] }[];
  unique: string[];
};

/** 설명 · 키워드 초안. 작성자가 받아들여야 반영된다(자동 저장 없음). */
export type DraftSuggestion = { description: string; keywords: string[]; routing?: ResearcherRoutingProfile; rationale: string; evidence: Evidence[] };

export type ImprovementDiagnosis = "below-min-score" | "margin-or-topk" | "llm-rejected" | "false-select" | "no-material";
/**
 * 진단별 개선 제안. 라우터 설정 변경은 다른 조사원에 영향이 있어 note 로 제안만 한다.
 * dataConflict: 제안의 제외 조건 · 제외 문장이 이 조사원의 데이터 표본에 여러 번 나오는 낱말을 담는다(데이터가 다루는 주제를 빼려는 제안). 화면이 경고한다.
 */
export type ImprovementSuggestion = {
  diagnosis: ImprovementDiagnosis;
  queries: string[];
  proposal: { description?: string; keywords?: string[]; routing?: ResearcherRoutingProfile; note?: string };
  evidence: Evidence[];
  dataConflict?: { terms: string[] };
};

// ── 운영 통계(server/authoring/stats) ────────────────────────────

/** 조사원 상세의 운영 피드백: 최근 실행에서 선택 수, 자료 0 비율, 기준값 근처 탈락 질의. */
export type ResearcherOperationalStats = {
  researcherId: number;
  window: { runs: number; from: string | null; to: string | null };
  selected: number;
  /** 선택된 실행 중 자료 0 인 비율(선택 0 이면 null). */
  zeroMaterialRate: number | null;
  nearMisses: { runId: number; query: string; score: number; threshold: number }[];
};
