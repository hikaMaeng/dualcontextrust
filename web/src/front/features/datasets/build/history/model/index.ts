import type { DatasetBuild, SourceRevision } from "dualcontext_domain/common";

// 빌드 이력의 순수 함수: revision 요약 · 갱신 시점.

/**
 * 출처 revision 의 한 줄 요약(데이터라 번역하지 않는다. 종류 이름은 화면이 리소스 키로 붙인다).
 * huggingface: commit sha 앞 12자 · files: 파일 수 · table: 행 수. 없으면 null.
 */
export function revisionSummary(revision: SourceRevision | null): { kind: SourceRevision["kind"]; value: string } | null {
  if (revision === null) return null;
  switch (revision.kind) {
    case "huggingface":
      return { kind: "huggingface", value: revision.sha.slice(0, 12) };
    case "files":
      return { kind: "files", value: revision.files.length.toLocaleString() };
    case "table":
      return { kind: "table", value: revision.rows.toLocaleString() };
  }
}

/**
 * 이력을 다시 읽을 열쇠: 최신 빌드가 바뀌거나(새 빌드) 상태가 바뀌면(끝남) 다시 읽는다. 진행 중 개수 변화로는 다시 읽지 않는다
 * (진행률은 만들기 카드에서 구독한다).
 */
export function historyKey(datasetId: number, latest: DatasetBuild | null): string {
  return `${datasetId}:${latest?.id ?? 0}:${latest?.status ?? ""}`;
}
