import type { DatasetReadiness, Researcher } from "dualcontext_domain/common";

/**
 * 「준비 중」 배지를 붙일 조사원의 준비 상태. 데이터셋 조사원(목록 응답이 datasetReadiness 를 채운다)이고 ready 가 아닐 때만 값을 돌려준다.
 * 그 밖(옛 테이블 · 다른 타입 · ready · 값 없음)은 null: 배지 없음. ready 가 아니면 라우팅 후보에서 빠진다(설계 dataset-design 「조사원 생성 화면」).
 */
export function pendingReadiness(item: Pick<Researcher, "type" | "datasetReadiness">): Exclude<DatasetReadiness, "ready"> | null {
  if ((item.type !== "pgvector" && item.type !== "hybrid") || !item.datasetReadiness || item.datasetReadiness === "ready") return null;
  return item.datasetReadiness;
}
