import type { DatasetReadiness, DatasetSourceKind } from "dualcontext_domain/common";
import { RSC } from "../resource";

// 여러 카드가 함께 쓰는 값 → 리소스 키 표(출처 종류 · 준비 상태). 값이 늘면 여기와 ../resource.ts 에 함께 더한다.

export const sourceKinds: DatasetSourceKind[] = ["upload", "huggingface", "folder", "table"];

export const kindKeys: Record<DatasetSourceKind, RSC> = {
  upload: RSC.DATASETS_KIND_UPLOAD_TEXT,
  huggingface: RSC.DATASETS_KIND_HUGGINGFACE_TEXT,
  folder: RSC.DATASETS_KIND_FOLDER_TEXT,
  table: RSC.DATASETS_KIND_TABLE_TEXT
};

export const readinessKeys: Record<DatasetReadiness, RSC> = {
  ready: RSC.DATASETS_READINESS_READY_STATUS,
  building: RSC.DATASETS_READINESS_BUILDING_STATUS,
  failed: RSC.DATASETS_READINESS_FAILED_STATUS,
  empty: RSC.DATASETS_READINESS_EMPTY_STATUS
};
