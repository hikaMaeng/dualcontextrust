/**
 * 토큰 사용량 계약. 서버의 계측(모델 요청 하나하나), 실행 로그 저장(augment_runs.usage), 관리자 화면 · MCP 응답이 같은 모양을 쓴다.
 * 설계: apps/dualcontext/docs/token-usage.md
 */

/** 토큰이 어느 일에 쓰였는가. other = 단계를 붙이지 않은 호출. */
export type UsageStage =
  | "analyze" | "prerequisites" | "dedupe" | "assess" | "synthesize"
  | "split" | "researcher-routing" | "collect" | "procedure-routing" | "writer"
  | "answer" | "evaluate" | "run-search" | "fit"
  /** 데이터셋 빌드의 임베딩 · 시험 검색. */
  | "dataset-build"
  /** 라우팅 작성 지원(점검 · 프로필 · 제안 · 질의 생성). */
  | "authoring"
  | "other";

export type UsageKind = "chat" | "embedding";

/**
 * 모델 요청 묶음의 합계. calls = 추론 서버에 보낸 HTTP 요청 수(재시도 · 형식 오류 재생성 포함), failed = 그중 실패.
 * input · output = 실효값(서버가 usage 를 알려 준 요청은 그 값, 아니면 토크나이저 어림). reasoning 은 output 에 **포함된** 추론 토큰이다.
 * measured = 입력 · 출력 모두 서버 값인 요청 수. estimatedInput · estimatedOutput = 같은 요청들을 토크나이저로만 센 값(대조용).
 * 서버가 받지 않은 요청(연결 실패 · 오류 상태 코드)은 토큰이 0 이다. ms = 요청 시간의 합(큐 대기 제외, 병렬이라 실행 시간보다 클 수 있다).
 */
export type TokenTally = {
  calls: number;
  failed: number;
  measured: number;
  input: number;
  output: number;
  reasoning: number;
  estimatedInput: number;
  estimatedOutput: number;
  ms: number;
};

/** 요청의 꼬리표. node 는 runNodeKey 규칙(그 밖에 query = 실행 질의 자체의 일). server · model 은 **그 요청을 보낼 때의** 주소(계정 정보 · 쿼리 제외)와 모델이다. */
export type UsageTags = { node: string; stage: UsageStage; kind: UsageKind; server: string; model: string; researcher?: string; /** 조사원 라우터의 모델 호출만: 판정한 그룹(개별 라우터는 조사원) 이름. */ router?: string };

/** 꼬리표가 모두 같은 요청의 합계. 채팅과 임베딩은 kind 가 달라 섞이지 않는다. */
export type UsageEntry = TokenTally & UsageTags;

/** 추론 서버에 보낸 HTTP 요청 하나. source 의 none = 서버가 받지 않아 토큰이 없다. */
export type UsageRequest = UsageTags & {
  /** 실행 안에서 끝난 순서(1부터). */
  seq: number;
  /** 끝난 시각(ISO). */
  at: string;
  ok: boolean;
  input: number;
  output: number;
  reasoning: number;
  estimatedInput: number;
  estimatedOutput: number;
  source: CallTokens["source"] | "none";
  ms: number;
};

/** 만들어진 글의 크기(토크나이저로 센 값). */
export type TextSize = { tokens: number; chars: number };

/** 한 노드에서 조사원이 컨텍스트 생성에 건넨 자료의 크기. */
export type MaterialUsage = TextSize & { node: string; researcher: string; count: number };

/** 조사원 라우터 한 갈래의 판정 결과: 후보 몇 개를 보고 몇 개를 골랐는가(토큰과 나란히 놓아 그 호출이 무엇을 냈는지 본다). */
export type RouteUsage = { node: string; router: string; candidates: number; selected: number };

export type RunUsage = {
  /** 어림에 쓴 토크나이저 이름. */
  tokenizer: string;
  entries: UsageEntry[];
  /** 요청 기록(끝난 순서). 상한을 넘은 것은 담지 않고 droppedRequests 로 센다(합계 entries 에는 모두 들어 있다). */
  requests: UsageRequest[];
  droppedRequests: number;
  materials: MaterialUsage[];
  /** 조사원 라우터의 판정 결과. 이 기록 전의 실행에는 없다. */
  routes?: RouteUsage[];
  /** 키 = 노드 키. 그 노드가 만든 컨텍스트(classic 증강, 컨텍스트 아이템). */
  contexts: Record<string, TextSize>;
  /** 실행이 내놓은 최종 컨텍스트. 아직 없으면 null. */
  context: TextSize | null;
};

/** 모델 호출 한 건(LlmCall)의 토큰. source: server = 둘 다 서버 값, estimate = 둘 다 어림, mixed = 하나만 서버 값. */
export type CallTokens = {
  input: number;
  output: number;
  reasoning: number;
  source: "server" | "estimate" | "mixed";
  estimatedInput: number;
  estimatedOutput: number;
};

/** 실행 목록 한 줄의 모델별 합계. */
export type ModelTally = { kind: UsageKind; server: string; model: string; input: number; output: number; calls: number; measured: number };

/** 실행 목록 한 줄에 싣는 토큰. 채팅과 임베딩은 models 의 kind 로 나뉜다. */
export type RunTokenSummary = { context: number | null; models: ModelTally[] };

export const emptyTally = (): TokenTally => ({ calls: 0, failed: 0, measured: 0, input: 0, output: 0, reasoning: 0, estimatedInput: 0, estimatedOutput: 0, ms: 0 });

const tallyKeys = Object.keys(emptyTally()) as (keyof TokenTally)[];

export function addTally(into: TokenTally, part: TokenTally): TokenTally {
  for (const key of tallyKeys) into[key] += part[key];
  return into;
}

export const sumTally = (entries: TokenTally[]): TokenTally => entries.reduce(addTally, emptyTally());

/** 채팅과 임베딩을 따로 합친다. 둘을 더한 수는 만들지 않는다(단가가 다르고 서버 · 모델이 다르다). */
export const splitUsage = <T extends TokenTally & { kind: UsageKind }>(entries: T[]): Record<UsageKind, TokenTally> => ({
  chat: sumTally(entries.filter((entry) => entry.kind === "chat")),
  embedding: sumTally(entries.filter((entry) => entry.kind === "embedding"))
});

export type UsageGroup = TokenTally & { key: string };

/** 항목을 keyOf 로 묶어 합친다. 토큰(입력 + 출력)이 많은 순, 같으면 먼저 나온 순. */
export function groupUsage(entries: UsageEntry[], keyOf: (entry: UsageEntry) => string): UsageGroup[] {
  const groups = new Map<string, UsageGroup>();
  for (const entry of entries) {
    const key = keyOf(entry);
    let group = groups.get(key);
    if (!group) groups.set(key, (group = { key, ...emptyTally() }));
    addTally(group, entry);
  }
  return [...groups.values()].sort((a, b) => b.input + b.output - (a.input + a.output));
}
