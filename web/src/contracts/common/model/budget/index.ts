/**
 * 컨텍스트 예산과 「맞추기」(크기 상한에 맞춰 줄이기)의 계약. 도메인 계산, 서버 어댑터, MCP 인자, 실행 로그(augment_runs.budget), 관리자 화면이 같은 모양을 쓴다.
 * 설계: apps/dualcontext/docs/context-budget.md
 */

/** 최종 컨텍스트의 크기 등급. 호출자는 토큰 수가 아니라 이 이름만 고른다. */
export type ContextSize = "small" | "medium" | "large";
export const contextSizes = ["small", "medium", "large"] as const satisfies readonly ContextSize[];

/** 등급의 내부 정의(토큰). 실측 최종 컨텍스트(light 1,244 · middle 5,160)에서 잡은 시작값이다. */
export const sizeTokens: Record<ContextSize, number> = { small: 1_500, medium: 4_000, large: 12_000 };

/** AI 서버 설정의 기본 컨텍스트 창(요청 하나가 쓸 수 있는 토큰). 0 = 알 수 없음(예산 · 호출 전 검사를 끈다). */
export const defaultContextTokens = 150_000;
/** 0 이 아니면 이 값 이상이어야 한다. */
export const minContextTokens = 4_000;
export const maxContextTokens = 4_000_000;

/**
 * 노드의 라이터 창을 나눈 몫(토큰). 창 = frame(프롬프트 틀) + reserve(출력 여유, 추론 포함) + root(조사원 결과와 의존 컨텍스트의 입력 예산).
 * node = 노드 글 하나의 출력 상한(reserve - reasoning), input = 어떤 호출의 프롬프트도 넘으면 안 되는 크기(창 - reasoning).
 */
export type BudgetLimits = { window: number; reserve: number; root: number; node: number; reasoning: number; frame: number; input: number };

/** 노드 하나의 상한. cap = 이 노드가 만드는 컨텍스트의 상한, share = 이 노드의 조사원 결과 몫이자 사전 컨텍스트 하나의 상한. */
export type NodeCap = { cap: number; share: number };

/**
 * 어디에서 맞췄는가. output = 노드가 만든 컨텍스트, provided = 의존하는 쪽에 건넬 때, materials = 라이터에 건넨 자료, final = 크기 인자에 따른 최종 축약.
 */
export type FitKind = "output" | "provided" | "materials" | "final";

/** 맞춘 방법. as-is = 상한 안, cleaned = 중복 · 틀 문구 제거, compressed = 모델 축약, cut = 단락 단위 덜어내기(원문 그대로의 부분집합), trimmed = 자료 수 · 길이 줄이기. */
export type FitMethod = "as-is" | "cleaned" | "compressed" | "cut" | "trimmed";

/** 남긴 수치 · 식별자 · 출처 번호의 수. priority 는 질의에 닿는 단락에 있는 것. added = 원문에 없는데 생긴 수치. */
export type KeyCount = { total: number; kept: number };

export type FitReport = {
  node: string;
  kind: FitKind;
  /** 조사원 하나의 출력을 자른 기록(kind = materials)의 조사원 이름. 이때 cap 은 그 조사원의 몫이다. */
  researcher?: string;
  cap: number;
  before: number;
  after: number;
  method: FitMethod;
  /** 모델 축약 호출 수. */
  attempts: number;
  keys: KeyCount;
  priority: KeyCount;
  added: number;
  /** 모델 축약이 실패한 이유(덜어내기로 되돌아갔다). */
  error?: string;
};

/** 실행 하나의 예산 기록. */
export type RunBudgetRecord = {
  /** 예산을 쓰지 않은 실행(창 0)은 null. */
  limits: BudgetLimits | null;
  /** 크기 인자. 없으면 최종 컨텍스트를 줄이지 않는다. */
  size: ContextSize | null;
  /** 노드 키 → 출력 상한. */
  caps: Record<string, number>;
  /** 상한에 걸려 손댄 것과 최종 맞춤(상한 안이어도 크기 인자가 있으면 남긴다). */
  fits: FitReport[];
  /** fits 상한을 넘어 버린 기록 수. */
  droppedFits: number;
  /** 최종 맞춤 전의 컨텍스트(줄였을 때만). */
  original?: string;
};
