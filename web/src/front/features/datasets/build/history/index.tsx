import { memo, useEffect, useState } from "react";
import type { Dataset, DatasetBuild, SourceRevision } from "dualcontext_domain/common";
import type { Texts } from "../../../../i18n";
import { datasetsApi } from "../../client";
import { ApiErrorAlert, buildErrorKey } from "../../errors";
import { RSC as BUILD } from "../resource";
import { statusKeys } from "../labels";
import { historyKey, revisionSummary } from "./model";
import { RSC } from "./resource";

const revisionKeys: Record<SourceRevision["kind"], RSC> = {
  huggingface: RSC.DATASETS_HISTORY_REVISION_HUGGINGFACE_LABEL,
  files: RSC.DATASETS_HISTORY_REVISION_FILES_LABEL,
  table: RSC.DATASETS_HISTORY_REVISION_TABLE_LABEL
};

/**
 * 빌드 이력(`GET /datasets/:id/builds`, 새것 먼저 10개): 상태 · 개수 · 실패 이유 · 출처 revision · 시각. 활성 빌드에 표시.
 * 최신 빌드가 바뀌거나 끝날 때 다시 읽는다(진행률은 만들기 카드에서 구독한다).
 */
export const BuildHistory = memo(function BuildHistory({ dataset, t }: { dataset: Dataset; t: Texts }) {
  /** 이력 목록. 키: historyKey(데이터셋 · 최신 빌드 id · 상태) · 범위: 이 카드 · 상한: 10개 · 비우는 주체: 다음 읽기가 덮어쓴다. */
  const [history, setHistory] = useState<{ status: "loading" | "ready" | "failed"; items: DatasetBuild[]; error?: unknown }>({ status: "loading", items: [] });
  const key = historyKey(dataset.id, dataset.latestBuild);
  const datasetId = dataset.id;

  useEffect(() => {
    let live = true;
    setHistory((current) => ({ status: "loading", items: current.items }));
    datasetsApi
      .listBuilds(datasetId)
      .then((items) => live && setHistory({ status: "ready", items }))
      .catch((error: unknown) => live && setHistory({ status: "failed", items: [], error }));
    return () => {
      live = false;
    };
    // 열쇠(key)에 데이터셋 id 가 들어 있다.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  return (
    <div className="grid gap-2 border-t border-line pt-4" data-testid="dataset-build-history">
      <h4 className="text-sm font-medium">{t[RSC.DATASETS_HISTORY_TITLE_TEXT]}</h4>
      {history.status === "loading" && history.items.length === 0 && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_HISTORY_LOADING_STATUS]}</p>}
      {history.status === "failed" && <ApiErrorAlert error={history.error} fallback={t[RSC.DATASETS_HISTORY_FAILED_ALERT]} t={t} />}
      {history.status === "ready" && history.items.length === 0 && <p className="text-sm text-muted">{t[RSC.DATASETS_HISTORY_EMPTY_MESSAGE]}</p>}
      {history.items.length > 0 && (
        <ol aria-label={t[RSC.DATASETS_HISTORY_LIST_LABEL]} className="grid gap-1">
          {history.items.map((build) => {
            const revision = revisionSummary(build.revision);
            return (
              <li key={build.id} data-build-id={build.id} data-status={build.status} className="grid gap-0.5 rounded-md border border-line bg-canvas px-3 py-2 text-xs">
                <span className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5">
                  <span className="font-medium">
                    {t[RSC.DATASETS_HISTORY_BUILD_TEXT]} {build.id}
                  </span>
                  <span className={build.status === "failed" ? "text-danger" : "text-muted"}>{t[statusKeys[build.status]]}</span>
                  {build.id === dataset.activeBuildId && <span className="rounded border border-accent px-1 text-accent">{t[RSC.DATASETS_HISTORY_ACTIVE_TEXT]}</span>}
                  <time dateTime={build.createdAt} className="text-muted">{new Date(build.createdAt).toLocaleString()}</time>
                </span>
                <span className="flex flex-wrap gap-x-3 text-muted">
                  <span>{t[BUILD.DATASETS_BUILD_DOCUMENTS_READ_LABEL]} {build.counts.documentsRead.toLocaleString()}</span>
                  <span>{t[BUILD.DATASETS_BUILD_CHUNKS_MADE_LABEL]} {build.counts.chunksMade.toLocaleString()}</span>
                  <span>{t[BUILD.DATASETS_BUILD_VECTORS_STORED_LABEL]} {build.counts.vectorsStored.toLocaleString()}</span>
                  {build.counts.vectorsCopied > 0 && <span>{t[BUILD.DATASETS_BUILD_VECTORS_COPIED_LABEL]} {build.counts.vectorsCopied.toLocaleString()}</span>}
                  {revision !== null && (
                    <span>
                      {t[revisionKeys[revision.kind]]} <span className="font-mono">{revision.value}</span>
                    </span>
                  )}
                </span>
                {build.errorCode !== null && (
                  <span className="text-danger" data-error-code={build.errorCode}>{t[buildErrorKey(build.errorCode)]}</span>
                )}
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
});
