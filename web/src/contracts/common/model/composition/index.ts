/**
 * 토큰 구성: 실행 하나 또는 여러 실행의 토큰이 어느 공정 · 노드 · 라우터에 쓰였는가(비중). 화면과 관리자 API 가 같은 계산을 쓴다.
 * 설계: apps/dualcontext/docs/token-composition.md
 */
import type { FitKind, RunBudgetRecord } from "../budget/index.js";
import { runNodeKey } from "../run-node/index.js";
import { addTally, emptyTally, type RunUsage, type TokenTally, type UsageEntry } from "../usage/index.js";

/**
 * 토큰이 속한 범위. generation = 컨텍스트를 만드는 일(MCP 호출에도 있다), compare = 시험 실행의 비교 답변(증강 전 · 후, MCP 호출에는 없다),
 * record = 실행 로그의 질의 검색용 계측. 비중은 generation 안에서만 낸다.
 */
export type UsageScopeKind = "generation" | "compare" | "record";
export const usageScopes: UsageScopeKind[] = ["generation", "compare", "record"];

export function scopeOf(entry: Pick<UsageEntry, "node" | "stage">): UsageScopeKind {
  if (entry.stage === "run-search") return "record";
  if (entry.node === runNodeKey.finalAnswer("before") || entry.node === runNodeKey.finalAnswer("after")) return "compare";
  return "generation";
}

/** 여러 실행을 합칠 때의 노드 이름: 아이템 · 라운드 번호를 뗀 종류. */
export const nodeKindOf = (node: string): string => (node.startsWith("answer:") && scopeOf({ node, stage: "answer" }) === "compare" ? node : node.split(":")[0]);

/** 비중이 붙은 합계. share = (입력 + 출력) / 생성 범위의 채팅 합계(0~1). */
export type ShareRow = TokenTally & { key: string; share: number };
export type CellRow = ShareRow & { node: string; stage: string };
/** judged = 판정 횟수, candidates · selected = 본 후보 수 · 고른 수의 합, empty = 아무것도 고르지 않은 판정 수. */
export type RouterRow = ShareRow & { judged: number; candidates: number; selected: number; empty: number };
export type MaterialRow = { key: string; nodes: number; count: number; tokens: number };
export type FitRow = { key: FitKind; count: number; before: number; after: number };

export type Composition = {
  /** 합친 실행 수. */
  runs: number;
  chat: Record<UsageScopeKind, TokenTally>;
  embedding: Record<UsageScopeKind, TokenTally>;
  /** 생성 범위의 채팅만(많은 순). */
  stages: ShareRow[];
  nodes: ShareRow[];
  cells: CellRow[];
  routers: RouterRow[];
  materials: MaterialRow[];
  fits: FitRow[];
  /** 실행이 내놓은 최종 컨텍스트 토큰의 합. */
  contextTokens: number;
};

export type CompositionInput = { usage: RunUsage; budget?: RunBudgetRecord | null };

const total = (tally: TokenTally) => tally.input + tally.output;
const scoped = (): Record<UsageScopeKind, TokenTally> => ({ generation: emptyTally(), compare: emptyTally(), record: emptyTally() });

function grouped<T extends TokenTally>(map: Map<string, T>, key: string, create: () => T, part: TokenTally) {
  let found = map.get(key);
  if (!found) map.set(key, (found = create()));
  addTally(found, part);
  return found;
}

/** nodeKey 로 노드를 묶는다(한 실행은 노드 그대로, 여러 실행은 nodeKindOf). 줄은 토큰이 많은 순, 같으면 먼저 나온 순. */
export function compositionOf(inputs: CompositionInput[], nodeKey: (node: string) => string = (node) => node): Composition {
  const chat = scoped();
  const embedding = scoped();
  const stages = new Map<string, ShareRow>();
  const nodes = new Map<string, ShareRow>();
  const cells = new Map<string, CellRow>();
  const routers = new Map<string, RouterRow>();
  const materials = new Map<string, MaterialRow>();
  const fits = new Map<FitKind, FitRow>();
  const row = (key: string) => () => ({ key, share: 0, ...emptyTally() });
  const router = (key: string) => () => ({ key, share: 0, judged: 0, candidates: 0, selected: 0, empty: 0, ...emptyTally() });
  let contextTokens = 0;

  for (const { usage, budget } of inputs) {
    for (const entry of usage.entries) {
      const scope = scopeOf(entry);
      addTally((entry.kind === "chat" ? chat : embedding)[scope], entry);
      if (entry.kind !== "chat" || scope !== "generation") continue;
      const node = nodeKey(entry.node);
      grouped(stages, entry.stage, row(entry.stage), entry);
      grouped(nodes, node, row(node), entry);
      const cell = JSON.stringify([node, entry.stage]);
      grouped(cells, cell, () => ({ ...row(cell)(), node, stage: entry.stage }), entry);
      if (entry.router !== undefined) grouped(routers, entry.router, router(entry.router), entry);
    }
    for (const route of usage.routes ?? []) {
      const found = grouped(routers, route.router, router(route.router), emptyTally()) as RouterRow;
      found.judged += 1;
      found.candidates += route.candidates;
      found.selected += route.selected;
      if (route.selected === 0) found.empty += 1;
    }
    for (const material of usage.materials) {
      let found = materials.get(material.researcher);
      if (!found) materials.set(material.researcher, (found = { key: material.researcher, nodes: 0, count: 0, tokens: 0 }));
      found.nodes += 1;
      found.count += material.count;
      found.tokens += material.tokens;
    }
    for (const fit of budget?.fits ?? []) {
      let found = fits.get(fit.kind);
      if (!found) fits.set(fit.kind, (found = { key: fit.kind, count: 0, before: 0, after: 0 }));
      found.count += 1;
      found.before += fit.before;
      found.after += fit.after;
    }
    contextTokens += usage.context?.tokens ?? 0;
  }

  const whole = total(chat.generation);
  const ranked = <T extends ShareRow>(map: Map<string, T>): T[] =>
    [...map.values()].map((entry) => ({ ...entry, share: whole === 0 ? 0 : total(entry) / whole })).sort((a, b) => total(b) - total(a));
  return {
    runs: inputs.length,
    chat,
    embedding,
    stages: ranked(stages),
    nodes: ranked(nodes),
    cells: ranked(cells),
    routers: ranked(routers),
    materials: [...materials.values()].sort((a, b) => b.tokens - a.tokens),
    fits: [...fits.values()],
    contextTokens
  };
}

/** 비교 화면의 한쪽에 들어간 실행. total = 생성 범위의 채팅 토큰. */
export type CompositionRun = { id: number; query: string; status: string; mode: string; size: string | null; durationMs: number | null; total: number; context: number | null };
/** missing = 요청했지만 없거나 토큰 장부가 없는 실행 번호. */
export type CompositionSide = { composition: Composition; runs: CompositionRun[]; missing: number[] };
export type CompositionReport = { a: CompositionSide; b: CompositionSide | null };

/** 한 번에 합치는 실행 수의 상한. */
export const maxCompositionRuns = 200;

/** `350-354, 360` 꼴의 실행 번호 목록. 중복은 한 번, 오름차순. 형식이 틀리거나 비었거나 상한을 넘으면 null. */
export function parseRunIds(text: string): number[] | null {
  const ids = new Set<number>();
  for (const part of text.split(",").map((piece) => piece.trim()).filter(Boolean)) {
    const match = /^#?(\d{1,9})(?:\s*-\s*#?(\d{1,9}))?$/.exec(part);
    if (!match) return null;
    const from = Number(match[1]);
    const to = match[2] === undefined ? from : Number(match[2]);
    if (from < 1 || to < from || to - from >= maxCompositionRuns) return null;
    for (let id = from; id <= to; id += 1) ids.add(id);
    if (ids.size > maxCompositionRuns) return null;
  }
  return ids.size === 0 ? null : [...ids].sort((a, b) => a - b);
}
