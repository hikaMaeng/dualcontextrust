import type { DatasetBuildStatus } from "dualcontext_domain/common";
import { RSC } from "./resource";

/** 빌드 상태 → 리소스 키. 만들기 카드와 빌드 이력이 함께 쓴다. 상태가 늘면 컴파일 오류가 난다. */
export const statusKeys: Record<DatasetBuildStatus, RSC> = {
  queued: RSC.DATASETS_BUILD_STATUS_QUEUED_STATUS,
  fetching: RSC.DATASETS_BUILD_STATUS_FETCHING_STATUS,
  parsing: RSC.DATASETS_BUILD_STATUS_PARSING_STATUS,
  chunking: RSC.DATASETS_BUILD_STATUS_CHUNKING_STATUS,
  embedding: RSC.DATASETS_BUILD_STATUS_EMBEDDING_STATUS,
  indexing: RSC.DATASETS_BUILD_STATUS_INDEXING_STATUS,
  ready: RSC.DATASETS_BUILD_STATUS_READY_STATUS,
  failed: RSC.DATASETS_BUILD_STATUS_FAILED_STATUS,
  cancelled: RSC.DATASETS_BUILD_STATUS_CANCELLED_STATUS
};
