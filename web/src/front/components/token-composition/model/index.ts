import type { Composition, ShareRow, TokenTally } from "dualcontext_domain/common";

export const tokensOf = (tally: Pick<TokenTally, "input" | "output">): number => tally.input + tally.output;

/** 비중(0~1)의 표기. 0 보다 크지만 0.1% 에 못 미치면 `<0.1%`. */
export function percent(share: number): string {
  if (share > 0 && share < 0.001) return "<0.1%";
  return `${(share * 100).toFixed(1)}%`;
}

/** 실행 하나당 토큰(반올림). */
export const perRun = (value: number, runs: number): number => (runs === 0 ? 0 : Math.round(value / runs));

export type SideValue = { tokens: number; share: number };
export type CompareRow = { key: string; a: SideValue; b: SideValue; delta: number };

/** 두 쪽의 같은 이름 줄을 맞춘다. 값은 실행당 토큰과 비중, delta = b - a. 한쪽에 없으면 0. 둘 중 큰 쪽이 많은 순. */
export function compareRows(a: ShareRow[], runsA: number, b: ShareRow[], runsB: number): CompareRow[] {
  const value = (rows: ShareRow[], runs: number, key: string): SideValue => {
    const row = rows.find((entry) => entry.key === key);
    return row ? { tokens: perRun(tokensOf(row), runs), share: row.share } : { tokens: 0, share: 0 };
  };
  return [...new Set([...a, ...b].map((row) => row.key))]
    .map((key) => {
      const left = value(a, runsA, key);
      const right = value(b, runsB, key);
      return { key, a: left, b: right, delta: right.tokens - left.tokens };
    })
    .sort((x, y) => Math.max(y.a.tokens, y.b.tokens) - Math.max(x.a.tokens, x.b.tokens));
}

export type Matrix = { stages: string[]; rows: { node: string; share: number; cells: Record<string, number> }[] };

/** 노드 × 공정의 비중 표. 줄 · 칸의 순서는 많이 쓴 순이다. */
export function matrixOf(composition: Composition): Matrix {
  return {
    stages: composition.stages.map((row) => row.key),
    rows: composition.nodes.map((node) => ({
      node: node.key,
      share: node.share,
      cells: Object.fromEntries(composition.cells.filter((cell) => cell.node === node.key).map((cell) => [cell.stage, cell.share]))
    }))
  };
}
