import type { ResearcherGroup, RouterInstance } from "dualcontext_domain/common";

/** 서버 GET /routers 의 한 행: 라우터 인스턴스와 그것을 쓰는 그룹 이름들. */
export type RouterRow = RouterInstance & { groups: string[] };

/** 서버 GET /researcher-groups 의 한 행: 그룹과 소속 조사원 수. */
export type GroupRow = ResearcherGroup & { researcherCount: number };

/** 기본 그룹(옛 「전역 라우터」)의 id. 지울 수 없다. */
export const DEFAULT_GROUP_ID = 1;

/** 저장 · 삭제 뒤에 목록을 다시 읽는 함수. */
export type Reload = () => Promise<void>;
