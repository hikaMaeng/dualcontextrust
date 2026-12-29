import { observe, share } from "../../../lib/changes";
import { useEffect, useState, type ReactNode } from "react";
import type { Dataset, DatasetBuild } from "dualcontext_domain/common";
import { Button } from "../../../components/ui/button";
import type { Texts } from "../../../i18n";
import { ApiFailure, datasetsApi } from "../client";
import { DatasetCard } from "../frame";
import { readinessKeys } from "../labels";
import type { DraftProblem } from "../model";
import { DraftProblems } from "../problems";
import { RSC as SECTION } from "../resource";
import { buildErrorKey } from "../errors";
import { BuildHistory } from "./history";
import { statusKeys } from "./labels";
import { buildProgress, canCancel, isActiveBuild, percent } from "./model";
import { RSC } from "./resource";
import { TestSearch } from "./search";

type Props = {
  /** 저장된 데이터셋(새 데이터셋을 아직 저장하지 않았으면 null). */
  dataset: Dataset | null;
  /** 편집 중이면 저장 버튼과 이름 · 설명(children)을 보인다. */
  editing: boolean;
  dirty: boolean;
  problems: DraftProblem[];
  /** 미리보기가 표본 비율로 늘린 예상 청크 수. */
  estimatedChunks: number | null;
  onSave(): Promise<Dataset>;
  /** 새로 받은 빌드 상태를 목록의 데이터셋에 반영한다. */
  onBuild: (build: DatasetBuild) => void;
  /** 빌드가 끝나면 데이터셋(준비 상태 · 활성 빌드)을 다시 읽는다. */
  onRefresh(id: number): Promise<void>;
  t: Texts;
  children?: ReactNode;
};


type Notice = { kind: "saved" } | { kind: "error"; key: RSC | SECTION } | null;

/**
 * 카드 5 만들기: 예상 청크 수, 저장 · 적재 시작, 진행률(role=progressbar) · 단계별 개수 · 취소 · 오류, 활성 빌드가 있으면 시험 검색.
 * 진행 중인 빌드는 변경 알림이 오면 다시 읽고, 끝나면 데이터셋을 다시 읽어 준비 상태를 갱신한다.
 */
export function BuildCard({ dataset, editing, dirty, problems, estimatedChunks, onSave, onBuild, onRefresh, t, children }: Props) {
  const [busy, setBusy] = useState<"saving" | "starting" | "cancelling" | null>(null);
  const [notice, setNotice] = useState<Notice>(null);
  const [pollFailed, setPollFailed] = useState(false);
  const saved = dataset?.latestBuild ?? null;
  const [observed, setProgress] = useState<{ base: DatasetBuild; value: DatasetBuild } | null>(null);
  const build = observed && observed.base === saved ? observed.value : saved;
  const datasetId = dataset?.id ?? null;

  useEffect(() => {
    if (busy === "cancelling" || datasetId === null || !saved || !isActiveBuild(saved)) return;
    let latest = saved;
    return observe(`build:${saved.id}`, async signal => {
      const next = await datasetsApi.getBuild(datasetId, saved.id, signal);
      signal.throwIfAborted();
      setPollFailed(false);
      if (share(latest, next) === latest) return;
      latest = next;
      if (isActiveBuild(next)) setProgress({ base: saved, value: next });
      else {
        onBuild(next);
        await onRefresh(datasetId);
      }
    }, { onError: () => setPollFailed(true), complete: () => !isActiveBuild(latest) }).stop;
  }, [datasetId, saved, busy, onBuild, onRefresh]);

  const start = async (id: number) => {
    setBusy("starting");
    try {
      onBuild(await datasetsApi.startBuild(id, { resync: false }));
      setNotice(null);
    } catch {
      setNotice({ kind: "error", key: RSC.DATASETS_BUILD_START_FAILED_ALERT });
    } finally {
      setBusy(null);
    }
  };

  const save = async (andBuild: boolean) => {
    setBusy("saving");
    let saved: Dataset;
    try {
      saved = await onSave();
      setNotice({ kind: "saved" });
    } catch (error) {
      setNotice({ kind: "error", key: error instanceof ApiFailure && error.status === 409 ? SECTION.DATASETS_SECTION_NAME_TAKEN_ALERT : SECTION.DATASETS_SECTION_SAVE_FAILED_ALERT });
      setBusy(null);
      return;
    }
    setBusy(null);
    if (andBuild) await start(saved.id);
  };

  const cancel = async () => {
    if (dataset === null || build === null) return;
    setBusy("cancelling");
    try {
      onBuild(await datasetsApi.cancelBuild(dataset.id, build.id));
    } catch {
      setNotice({ kind: "error", key: RSC.DATASETS_BUILD_CANCEL_FAILED_ALERT });
    } finally {
      setBusy(null);
    }
  };

  const active = isActiveBuild(build);
  const progress = percent(buildProgress(build));
  const blocked = problems.length > 0;

  return (
    <DatasetCard id="dataset-build" step={5} testId="dataset-card-build" title={t[RSC.DATASETS_BUILD_TITLE_TEXT]} description={t[RSC.DATASETS_BUILD_DESCRIPTION_MESSAGE]}>
      {editing && children}
      <dl className="flex flex-wrap gap-x-6 gap-y-1 text-sm">
        {estimatedChunks !== null && (
          <div className="flex gap-2">
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_ESTIMATED_LABEL]}</dt>
            <dd>{estimatedChunks.toLocaleString()}</dd>
          </div>
        )}
        {dataset !== null && (
          <div className="flex gap-2">
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_READINESS_LABEL]}</dt>
            <dd data-testid="dataset-readiness" data-readiness={dataset.readiness}>{t[readinessKeys[dataset.readiness]]}</dd>
          </div>
        )}
      </dl>
      {editing && <DraftProblems problems={problems} t={t} />}
      <div className="flex flex-wrap items-center gap-2">
        {editing && (
          <>
            <Button type="button" variant="outline" data-testid="dataset-save" disabled={busy !== null || blocked || !dirty} onClick={() => void save(false)}>
              {t[RSC.DATASETS_BUILD_SAVE_BUTTON]}
            </Button>
            <Button type="button" data-testid="dataset-save-build" disabled={busy !== null || blocked || active} onClick={() => void save(true)}>
              {t[RSC.DATASETS_BUILD_SAVE_AND_BUILD_BUTTON]}
            </Button>
          </>
        )}
        {!editing && dataset !== null && (
          <Button type="button" data-testid="dataset-build-start" disabled={busy !== null || active} onClick={() => void start(dataset.id)}>
            {t[dataset.latestBuild === null ? RSC.DATASETS_BUILD_START_BUTTON : RSC.DATASETS_BUILD_REBUILD_BUTTON]}
          </Button>
        )}
        {canCancel(build) && (
          <Button type="button" variant="outline" className="text-danger" data-testid="dataset-build-cancel" disabled={busy !== null} onClick={() => void cancel()}>
            {t[RSC.DATASETS_BUILD_CANCEL_BUTTON]}
          </Button>
        )}
        {busy === "saving" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_BUILD_SAVING_STATUS]}</p>}
        {notice?.kind === "saved" && busy === null && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_BUILD_SAVED_STATUS]}</p>}
        {notice?.kind === "error" && <p role="alert" className="text-sm text-danger">{t[notice.key]}</p>}
      </div>
      {editing && dataset === null && <p className="text-sm text-muted">{t[RSC.DATASETS_BUILD_UNSAVED_MESSAGE]}</p>}
      {dataset !== null && build === null && <p className="text-sm text-muted">{t[RSC.DATASETS_BUILD_NONE_MESSAGE]}</p>}
      {build !== null && (
        <div className="grid gap-2" data-testid="dataset-build-status" data-status={build.status}>
          <div className="flex items-center justify-between gap-3 text-sm">
            <span id="dataset-build-progress-label">{t[RSC.DATASETS_BUILD_PROGRESS_LABEL]}</span>
            <span role="status" className={build.status === "failed" ? "text-danger" : "text-muted"}>
              {t[statusKeys[build.status]]}
              {progress !== null && ` · ${progress}%`}
            </span>
          </div>
          <div
            role="progressbar"
            aria-labelledby="dataset-build-progress-label"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={progress ?? undefined}
            aria-valuetext={t[statusKeys[build.status]]}
            className="h-2 overflow-hidden rounded-full bg-canvas"
          >
            <div
              className={
                build.status === "failed"
                  ? "h-full bg-danger"
                  : build.status === "cancelled"
                    ? "h-full bg-line"
                    : active && progress === null
                      ? "h-full w-1/3 animate-pulse bg-accent"
                      : "h-full bg-accent transition-[width]"
              }
              style={progress !== null ? { width: `${progress}%` } : undefined}
            />
          </div>
          <dl aria-label={t[RSC.DATASETS_BUILD_COUNTS_LABEL]} className="grid grid-cols-2 gap-x-6 gap-y-1 text-sm sm:grid-cols-[auto_1fr_auto_1fr]">
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_DOCUMENTS_READ_LABEL]}</dt>
            <dd>
              {build.counts.documentsRead.toLocaleString()}
              {build.expectedDocuments !== null && ` / ${build.expectedDocuments.toLocaleString()}`}
            </dd>
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_CHUNKS_MADE_LABEL]}</dt>
            <dd>{build.counts.chunksMade.toLocaleString()}</dd>
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_VECTORS_STORED_LABEL]}</dt>
            <dd>{build.counts.vectorsStored.toLocaleString()}</dd>
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_VECTORS_COPIED_LABEL]}</dt>
            <dd>{build.counts.vectorsCopied.toLocaleString()}</dd>
            <dt className="text-muted">{t[RSC.DATASETS_BUILD_DOCUMENTS_SKIPPED_LABEL]}</dt>
            <dd>{build.counts.documentsSkipped.toLocaleString()}</dd>
          </dl>
          {(build.errorCode !== null || build.error !== null) && (
            <p role="alert" data-error-code={build.errorCode ?? undefined} className="grid gap-0.5 text-sm text-danger">
              <span>
                {t[RSC.DATASETS_BUILD_ERROR_ALERT]} {build.errorCode !== null && t[buildErrorKey(build.errorCode)]}
              </span>
              {build.error !== null && <span className="font-mono text-xs text-muted">{build.error}</span>}
            </p>
          )}
          {pollFailed && <p role="alert" className="text-sm text-danger">{t[RSC.DATASETS_BUILD_POLL_FAILED_ALERT]}</p>}
        </div>
      )}
      {dataset !== null && dataset.activeBuildId !== null && <TestSearch datasetId={dataset.id} t={t} />}
      {dataset !== null && <BuildHistory dataset={dataset} t={t} />}
    </DatasetCard>
  );
}
