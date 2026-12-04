import type { DatasetMapping } from "dualcontext_domain/common";

// 필드 매핑 카드의 순수 함수: `{컬럼}` 템플릿 다루기.

export type MappingField = keyof DatasetMapping;

/** 화면에 보이는 매핑 칸 순서. */
export const mappingFields: MappingField[] = ["title", "body", "embedText", "sourceId"];

/** 템플릿이 참조하는 열 이름(나온 순서, 중복 없음). */
export function templateColumns(template: string): string[] {
  const names = [...template.matchAll(/\{([^{}\n]+)\}/g)].map((match) => match[1]);
  return [...new Set(names)];
}

/** 매핑 전체에서 미리보기 열에 없는 열 이름. 열 목록이 비면(아직 모름) 검사하지 않는다. */
export function unknownColumns(mapping: DatasetMapping, columns: string[]): string[] {
  if (columns.length === 0) return [];
  const known = new Set(columns);
  const used = mappingFields.flatMap((field) => templateColumns(mapping[field]));
  return [...new Set(used.filter((name) => !known.has(name)))];
}

/** 템플릿 끝에 열을 붙인다. 이미 글이 있으면 줄을 바꿔 붙인다(`{question}\n{answer}`). */
export function appendColumn(template: string, column: string): string {
  const token = `{${column}}`;
  return template.trim() === "" ? token : `${template}\n${token}`;
}
