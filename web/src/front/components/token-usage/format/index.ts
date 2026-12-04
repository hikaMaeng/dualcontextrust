/** 정확한 수(자리 구분). */
export const formatCount = (value: number): string => value.toLocaleString();

/** 좁은 자리(그래프 노드 · 목록)용 줄임: 999 · 1.2k · 34k · 1.2M. */
export function compactCount(value: number): string {
  if (value < 1000) return String(value);
  const [unit, mark] = value < 999_500 ? [1000, "k"] : [1_000_000, "M"];
  const scaled = value / unit;
  return `${scaled < 9.95 ? scaled.toFixed(1) : Math.round(scaled)}${mark}`;
}

/** 채팅 입력 · 출력의 언어 중립 표기(↑ 보낸 것, ↓ 받은 것). */
export const flow = (input: number, output: number): string => `↑${compactCount(input)} ↓${compactCount(output)}`;

/** 임베딩 입력의 표기. 채팅 토큰과 더하지 않고 따로 적는다. */
export const embedded = (input: number): string => `◇${compactCount(input)}`;
