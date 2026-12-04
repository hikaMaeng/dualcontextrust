// 데이터셋 영역 전체(index.tsx)와 여러 카드가 함께 쓰는 라벨(출처 종류 · 준비 상태). 카드 고유 문구는 각 카드 폴더의 resource.ts.
export enum RSC {
  DATASETS_SECTION_TITLE_TEXT = "datasets.section.title.text",
  DATASETS_SECTION_INTRO_MESSAGE = "datasets.section.intro.message",
  DATASETS_SECTION_CARDS_LABEL = "datasets.section.cards.label",
  DATASETS_SECTION_NAME_LABEL = "datasets.section.name.label",
  DATASETS_SECTION_DESCRIPTION_LABEL = "datasets.section.description.label",
  DATASETS_SECTION_SAVE_FAILED_ALERT = "datasets.section.save_failed.alert",
  DATASETS_SECTION_NAME_TAKEN_ALERT = "datasets.section.name_taken.alert",
  DATASETS_KIND_UPLOAD_TEXT = "datasets.kind.upload.text",
  DATASETS_KIND_HUGGINGFACE_TEXT = "datasets.kind.huggingface.text",
  DATASETS_KIND_FOLDER_TEXT = "datasets.kind.folder.text",
  DATASETS_KIND_TABLE_TEXT = "datasets.kind.table.text",
  DATASETS_READINESS_READY_STATUS = "datasets.readiness.ready.status",
  DATASETS_READINESS_BUILDING_STATUS = "datasets.readiness.building.status",
  DATASETS_READINESS_FAILED_STATUS = "datasets.readiness.failed.status",
  DATASETS_READINESS_EMPTY_STATUS = "datasets.readiness.empty.status"
}
