/** 조회 API 의 경로. b 가 비면 보내지 않는다. */
export function compositionPath(a: string, b: string): string {
  const params = new URLSearchParams({ a, ...(b.trim() === "" ? {} : { b }) });
  return `/runs/composition?${params}`;
}
