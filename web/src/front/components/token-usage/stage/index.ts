import type { UsageStage } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { RSC } from "../resource";

const stageKey: Record<UsageStage, RSC> = {
  analyze: RSC.TOKENS_STAGE_ANALYZE_TEXT,
  prerequisites: RSC.TOKENS_STAGE_PREREQUISITES_TEXT,
  dedupe: RSC.TOKENS_STAGE_DEDUPE_TEXT,
  assess: RSC.TOKENS_STAGE_ASSESS_TEXT,
  synthesize: RSC.TOKENS_STAGE_SYNTHESIZE_TEXT,
  split: RSC.TOKENS_STAGE_SPLIT_TEXT,
  "researcher-routing": RSC.TOKENS_STAGE_RESEARCHER_ROUTING_TEXT,
  collect: RSC.TOKENS_STAGE_COLLECT_TEXT,
  "procedure-routing": RSC.TOKENS_STAGE_PROCEDURE_ROUTING_TEXT,
  writer: RSC.TOKENS_STAGE_WRITER_TEXT,
  answer: RSC.TOKENS_STAGE_ANSWER_TEXT,
  evaluate: RSC.TOKENS_STAGE_EVALUATE_TEXT,
  "run-search": RSC.TOKENS_STAGE_RUN_SEARCH_TEXT,
  fit: RSC.TOKENS_STAGE_FIT_TEXT,
  "dataset-build": RSC.TOKENS_STAGE_DATASET_BUILD_TEXT,
  authoring: RSC.TOKENS_STAGE_AUTHORING_TEXT,
  other: RSC.TOKENS_STAGE_OTHER_TEXT
};

export const stageLabel = (stage: string, t: Texts): string => t[stageKey[stage as UsageStage] ?? RSC.TOKENS_STAGE_OTHER_TEXT];
