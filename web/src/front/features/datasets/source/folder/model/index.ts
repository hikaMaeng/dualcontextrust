// 폴더 출처의 순수 함수: 경로 이동 · glob 줄 입력.

/** 상위 폴더(볼륨 상대 경로). 최상위면 빈 문자열. */
export function parentPath(path: string): string {
  const parts = path.split("/").filter((part) => part !== "");
  return parts.slice(0, -1).join("/");
}

/** 경로 이동 표시용 조각: 각 조각과 거기까지의 경로. */
export function breadcrumbs(path: string): { name: string; path: string }[] {
  const parts = path.split("/").filter((part) => part !== "");
  return parts.map((name, index) => ({ name, path: parts.slice(0, index + 1).join("/") }));
}

/** 여러 줄 · 쉼표 입력을 glob 목록으로. */
export function globLines(text: string): string[] {
  return text.split(/[\n,]/).map((line) => line.trim()).filter((line) => line !== "");
}

/** glob 목록을 입력란 글로. */
export function globText(globs: string[]): string {
  return globs.join("\n");
}
