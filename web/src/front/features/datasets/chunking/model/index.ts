// 청킹 카드의 순수 함수: 표본 청크 토큰 분포(막대그래프 구간).

export type TokenBin = {
  /** 구간 [from, to) 의 토큰 수. 마지막 구간은 to 를 포함한다. */
  from: number;
  to: number;
  count: number;
  /** 구간 시작이 최대 토큰을 넘었는가(한도 초과 청크). */
  over: boolean;
};

/**
 * 표본 청크의 토큰 수를 같은 폭 구간으로 센다. 범위는 0 ~ max(최대 토큰, 관측 최대). 표본이 비면 빈 배열.
 * 구간 폭은 정수로 올림해 경계가 토큰 수와 맞게 한다.
 */
export function tokenHistogram(tokens: number[], maxTokens: number, bins = 10): TokenBin[] {
  if (tokens.length === 0 || bins < 1) return [];
  const top = Math.max(maxTokens, ...tokens, 1);
  const width = Math.max(1, Math.ceil(top / bins));
  const count = Math.ceil(top / width);
  const result: TokenBin[] = Array.from({ length: count }, (_, index) => ({ from: index * width, to: (index + 1) * width, count: 0, over: index * width >= maxTokens }));
  for (const value of tokens) {
    const index = Math.min(count - 1, Math.floor(value / width));
    result[index].count += 1;
  }
  return result;
}

/** 막대 높이 비율(0~1). 가장 큰 구간이 1. */
export function binRatio(bin: TokenBin, bins: TokenBin[]): number {
  const peak = Math.max(0, ...bins.map((item) => item.count));
  return peak === 0 ? 0 : bin.count / peak;
}

/** 숫자 입력란의 글을 0 이상 정수로 읽는다. 잘못되면 NaN(검증이 문제로 보인다). */
export function intField(text: string): number {
  return text.trim() === "" ? Number.NaN : Number(text);
}
