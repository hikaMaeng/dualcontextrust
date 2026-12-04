export * from "./types.js";
export * from "./api.js";

/** 짧은 설명 경고 기준(글자 수). 적재 스크립트(seed-data/load-datasets.mjs)의 기준과 같다. */
export const lintShortDescriptionChars = 40;
/** 조사원당 남기는 점검 기록 수. */
export const retainedChecksPerResearcher = 10;
/** 점검 LLM 반복 상한. */
export const maxCheckRepeats = 5;
