// 허깅페이스 설정 · 탐색 API 계약(/api/admin 아래). 토큰 값은 어떤 응답에도 들어가지 않는다(hasToken 만).
// 서버: apps/dualcontext/src/server/admin/huggingface, 클라이언트: src/server/huggingface.

/** `GET /settings/huggingface` · `PUT` 의 응답. */
export type HfSettingsView = { hasToken: boolean; updatedAt: string | null };

/** `PUT /settings/huggingface` 본문. token 이 비면 기존 값을 유지, clear 면 지운다. */
export type HfSettingsInput = { token?: string; clear?: boolean };

/** `POST /settings/huggingface/verify` — 저장된 토큰으로 whoami. 토큰이 없으면 ok=false, error="no-token". */
export type HfVerifyResult = {
  ok: boolean;
  /** 계정 이름. */
  name?: string;
  /** 토큰 권한(read · write · fineGrained). */
  role?: string;
  orgs?: string[];
  error?: string;
};

/** 접근 상태: public(공개) · granted(gated 승인됨 · 비공개 접근 가능) · pending(승인 대기) · none(gated 미신청 · 토큰 없음 · 권한 없음). */
export type HfAccess = "public" | "granted" | "pending" | "none";

/** `GET /hf/search?q=<검색어>&limit=<n>` — 데이터셋 검색(Hub API). */
export type HfSearchItem = {
  id: string;
  downloads: number;
  likes: number;
  gated: boolean;
  private: boolean;
  license: string | null;
  lastModified: string | null;
  description: string | null;
};
export type HfSearchResponse = { items: HfSearchItem[] };

/** `GET /hf/splits?dataset=<owner/name>` — 하위 집합 · 분할 · 행 수 · revision · 접근 상태. */
export type HfSplitsResponse = {
  dataset: string;
  /** 지금 시점의 commit sha. 빌드가 이 값으로 고정한다. */
  revision: string | null;
  access: HfAccess;
  gated: boolean;
  license: string | null;
  /** datasets-server 의 Parquet 변환본이 있는지. 없으면 저장소 원본 파일로 적재한다. */
  parquet: boolean;
  configs: { config: string; splits: { split: string; rows: number | null }[] }[];
};

/** `GET /hf/preview?dataset=&config=&split=&offset=&length=` — datasets-server /rows 표본(length 상한 100). */
export type HfPreviewResponse = {
  columns: { name: string; type: string }[];
  rows: Record<string, unknown>[];
  offset: number;
  total: number | null;
  truncated: boolean;
};
