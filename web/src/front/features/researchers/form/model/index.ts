import type { Researcher, ResearcherDraft, ResearcherRoutingProfile, ResearcherType, StageConfig } from "dualcontext_domain/common";
import { splitList } from "../../../../lib/api";
import { blankCrawler, toCrawlerConfig, toCrawlerForm, type CrawlerForm } from "../../crawler/index";
import { blankSearchOptions, searchOptionKeys, searchOptionsFromConfig, searchOptionsToConfig, type SearchOptionsForm } from "../../../datasets/search-options/model";

export type Form = {
  id: number | null;
  name: string;
  description: string;
  keywords: string;
  enabled: boolean;
  type: ResearcherType;
  procedureIds: number[];
  /** 기본 프로시저 id(문자열, 빈 문자열 = 없음). 연결된 프로시저 안에서만 고른다. */
  defaultProcedureId: string;
  topK: string;
  table: string;
  vectorColumn: string;
  reducedColumn: string;
  reducedDim: string;
  textColumn: string;
  titleColumn: string;
  /** 벡터 데이터(pgvector) 조사원의 데이터셋 id(문자열, 빈 문자열 = 없음: 옛 테이블 방식). */
  datasetId: string;
  /**
   * 데이터셋 조사원의 검색 옵션(perDoc · minScore · identifierSearch). 데이터셋 조사원일 때만 저장 본문에 실린다.
   * 옛 테이블 조사원에서 데이터셋으로 바꾸면 빈 값(서버 기본값)으로 시작한다: 옛 minScore(모델 종속 0.72 등)를 데이터셋으로 옮기지 않는다.
   */
  dsSearch: SearchOptionsForm;
  /**
   * 옛 테이블 조사원 설정 중 폼이 직접 고치지 않는 값(snippetChars · minScore · idColumn · identifierSearch 등). 테이블 방식으로 저장할 때만
   * 그대로 되돌려 보내 화면에 입력란이 없는 값이 지워지지 않게 한다. 데이터셋 방식 본문에는 섞지 않는다(서버 스키마가 모르는 키라 버려지고,
   * minScore · identifierSearch 는 dsSearch 와 이름이 겹친다).
   */
  pgExtra: Record<string, unknown>;
  path: string;
  /** 코드베이스 조사원: 출처(git 클론 | 볼륨 폴더), 레포 URL · ref · 하위 경로 · 토큰 환경 변수 이름 · 갱신 주기. 상한 설정은 화면에 없어 저장할 때 그대로 되돌려 보낸다. */
  cbSource: "git" | "directory";
  cbUrl: string;
  cbRef: string;
  cbSubPath: string;
  cbTokenEnv: string;
  cbRefresh: string;
  cbProjects: boolean;
  cbLimits: Record<string, unknown>;
  crawler: CrawlerForm;
  /** 개별 라우터. null 이면 전역 라우터가 고른다. */
  router: StageConfig | null;
  /** 소속 그룹 id(문자열). 그룹이 할당받은 라우터가 이 조사원을 고른다. */
  groupId: string;
  /** 라우팅 프로필(R4 실험 필드). null 이면 없다. 라우팅 카드가 고치고 저장 때 그대로 보낸다. */
  routing: ResearcherRoutingProfile | null;
};

/** 폼이 직접 고치는 벡터 데이터 설정 키(나머지는 pgExtra 로 보존한다). */
const pgEdited = new Set(["datasetId", "table", "vectorColumn", "textColumn", "titleColumn", "reducedColumn", "reducedDim", "topK"]);
/** 데이터셋 조사원이면 검색 옵션도 폼이 고친다(pgExtra 에 넣지 않는다). */
const datasetEdited = new Set<string>([...pgEdited, ...searchOptionKeys]);

export const blank: Form = {
  id: null, name: "", description: "", keywords: "", enabled: true, type: "pgvector", procedureIds: [], defaultProcedureId: "", topK: "3",
  table: "", vectorColumn: "embedding", reducedColumn: "", reducedDim: "", textColumn: "body", titleColumn: "title", datasetId: "", dsSearch: blankSearchOptions, pgExtra: {}, path: "", cbSource: "git", cbUrl: "", cbRef: "", cbSubPath: "", cbTokenEnv: "", cbRefresh: "24", cbProjects: false, cbLimits: {}, crawler: blankCrawler, router: null, groupId: "1", routing: null
};

export function toForm(item: Researcher): Form {
  const c = item.config as Record<string, string | number | undefined>;
  const hasDataset = (item.type === "pgvector" || item.type === "hybrid") && c.datasetId !== undefined;
  return {
    id: item.id, name: item.name, description: item.description, keywords: item.keywords.join(", "), enabled: item.enabled,
    type: item.type, procedureIds: item.procedureIds, defaultProcedureId: item.defaultProcedureId == null ? "" : String(item.defaultProcedureId), topK: String(c.topK ?? 3),
    table: String(c.table ?? ""), vectorColumn: String(c.vectorColumn ?? ""), reducedColumn: String(c.reducedColumn ?? ""),
    reducedDim: String(c.reducedDim ?? ""), textColumn: String(c.textColumn ?? ""), titleColumn: String(c.titleColumn ?? ""), path: String(c.path ?? ""), router: item.router ?? null, groupId: String(item.groupId),
    datasetId: hasDataset ? String(c.datasetId) : "",
    dsSearch: hasDataset ? searchOptionsFromConfig(item.config) : blankSearchOptions,
    pgExtra:
      item.type === "pgvector"
        ? Object.fromEntries(Object.entries(item.config).filter(([key]) => !(c.datasetId !== undefined ? datasetEdited : pgEdited).has(key)))
        : {},
    routing: item.routing ?? null,
    cbSource: c.source === "directory" ? "directory" : "git", cbUrl: String(c.url ?? ""), cbRef: String(c.ref ?? ""), cbSubPath: String(c.subPath ?? ""),
    cbTokenEnv: String(c.tokenEnv ?? ""), cbRefresh: String(c.refreshHours ?? 24), cbProjects: Boolean(c.projects),
    cbLimits: Object.fromEntries(["maxFiles", "maxRepoMB", "maxIndexSeconds"].filter((key) => c[key] !== undefined).map((key) => [key, c[key]])),
    crawler: toCrawlerForm(item.config)
  };
}

export function toBody(form: Form) {
  const config =
    form.type === "duckduckgo"
      ? { topK: Number(form.topK) }
      : form.type === "folder"
        ? { path: form.path, topK: Number(form.topK) }
        : form.type === "codebase"
          ? {
              ...form.cbLimits, source: form.cbSource, topK: Number(form.topK), refreshHours: Number(form.cbRefresh),
              ...(form.cbSource === "git"
                ? { url: form.cbUrl, ...(form.cbRef ? { ref: form.cbRef } : {}), ...(form.cbSubPath ? { subPath: form.cbSubPath } : {}), ...(form.cbTokenEnv ? { tokenEnv: form.cbTokenEnv } : {}) }
                : { path: form.path, ...(form.cbProjects ? { projects: true } : {}) })
            }
          : form.type === "crawler"
            ? toCrawlerConfig(form.crawler, Number(form.topK))
            : form.type === "hybrid" || form.datasetId !== ""
              ? { datasetId: form.datasetId === "" ? undefined : Number(form.datasetId), topK: Number(form.topK), ...searchOptionsToConfig(form.dsSearch) }
              : {
            ...form.pgExtra,
            table: form.table, vectorColumn: form.vectorColumn, textColumn: form.textColumn, topK: Number(form.topK),
            ...(form.titleColumn ? { titleColumn: form.titleColumn } : {}),
            ...(form.reducedColumn ? { reducedColumn: form.reducedColumn, reducedDim: Number(form.reducedDim) } : {})
          };
  return {
    name: form.name, description: form.description, keywords: splitList(form.keywords, /,/), enabled: form.enabled,
    type: form.type, config, procedureIds: form.procedureIds, defaultProcedureId: form.defaultProcedureId === "" || !form.procedureIds.includes(Number(form.defaultProcedureId)) ? null : Number(form.defaultProcedureId), router: form.router, groupId: Number(form.groupId),
    routing: form.routing
  };
}

/** 라우팅 카드가 점검할 저장 전 초안(서버가 저장할 모양과 같은 config). */
export function toDraft(form: Form): ResearcherDraft {
  const body = toBody(form);
  return { id: form.id, name: body.name, description: body.description, keywords: body.keywords, type: body.type, config: body.config, groupId: body.groupId, enabled: body.enabled, router: body.router, routing: body.routing };
}
