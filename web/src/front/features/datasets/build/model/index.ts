import type { DatasetBuild, DatasetBuildStatus, DatasetSourceKind } from "dualcontext_domain/common";

// 만들기 카드의 순수 함수: 진행률 · 폴링 · 취소 가능 여부.

const active: ReadonlySet<DatasetBuildStatus> = new Set(["queued", "fetching", "parsing", "chunking", "embedding", "indexing"]);

/** 아직 끝나지 않은 빌드인가(대기 포함). */
export function isActiveBuild(build: DatasetBuild | null): boolean {
  return build !== null && active.has(build.status);
}

/** 취소할 수 있는가. 끝난 빌드의 취소는 서버가 409 로 막는다. */
export function canCancel(build: DatasetBuild | null): boolean {
  return isActiveBuild(build);
}

/** 진행 중 빌드를 다시 읽을 간격(ms). 끝났으면 null(멈춘다). */
export function pollDelay(build: DatasetBuild | null, ms = 1500): number | null {
  return isActiveBuild(build) ? ms : null;
}

/**
 * 진행률(0~1). 단계 구간에 개수 비율을 얹는다: fetching 0~0.05, parsing · chunking 0.05~0.4(읽은 문서 / 예상 문서),
 * embedding 0.4~0.95, indexing 0.95, ready 1. 비율을 셀 수 없으면 null(진행률 막대가 값 없이 돈다). 실패 · 취소 · 대기는 null.
 * embedding 은 읽기 · 청킹과 배치 단위로 함께 흐르므로(서버 상태는 뒤로 가지 않는다) 예상 문서 수를 알면 읽은 문서 / 예상 문서를
 * 0.05~0.95 에 얹고 0.4 아래로는 내리지 않는다(chunking 에서 넘어올 때 줄지 않게). 모르면 저장한 벡터 / 만든 청크.
 */
export function buildProgress(build: DatasetBuild | null): number | null {
  if (build === null) return null;
  const { status, counts, expectedDocuments } = build;
  const between = (from: number, to: number, done: number, total: number | null) =>
    total === null || total <= 0 ? null : from + (to - from) * Math.min(1, Math.max(0, done / total));
  switch (status) {
    case "fetching":
      return 0.02;
    case "parsing":
    case "chunking":
      return between(0.05, 0.4, counts.documentsRead, expectedDocuments);
    case "embedding": {
      const byDocuments = between(0.05, 0.95, counts.documentsRead, expectedDocuments);
      return byDocuments === null ? between(0.4, 0.95, counts.vectorsStored, counts.chunksMade) : Math.max(0.4, byDocuments);
    }
    case "indexing":
      return 0.95;
    case "ready":
      return 1;
    default:
      return null;
  }
}

/** 진행률을 백분율 정수로. null 이면 null. */
export function percent(progress: number | null): number | null {
  return progress === null ? null : Math.round(progress * 100);
}

/** 「다시 동기화」(내용 해시가 같은 청크의 벡터 복사)를 쓰는 출처. 업로드는 같은 파일이라 의미가 없고, 기존 테이블은 다시 적재하지 않는다. */
export function supportsResync(kind: DatasetSourceKind): boolean {
  return kind === "folder" || kind === "huggingface";
}

/** 시험 검색 점수 표시(소수 셋째 자리). 식별자 일치처럼 점수가 없으면 null. */
export function scoreText(score: number | null): string | null {
  return score === null ? null : score.toFixed(3);
}
