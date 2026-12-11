import { useState } from "react";
import type { Dataset, DatasetBuild, DatasetSource } from "dualcontext_domain/common";
import { Field } from "../../../components/layout";
import { Button } from "../../../components/ui/button";
import { Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { isActiveBuild, supportsResync } from "../build/model";
import { datasetsApi, usedByOf } from "../client";
import { kindKeys, readinessKeys } from "../labels";
import type { SectionMode } from "../model";
import { RSC } from "./resource";

type Props = {
  datasets: Dataset[] | null;
  listStatus: "loading" | "ready" | "failed";
  selected: Dataset | null;
  required?: boolean;
  /** 옛 테이블 조사원이면 그 테이블 이름. */
  legacyTable: string | null;
  mode: SectionMode;
  onSelect: (id: number | null) => void;
  onNew: () => void;
  onEdit: () => void;
  onClose: () => void;
  onBuild: (build: DatasetBuild) => void;
  onDeleted: (id: number) => void;
  t: Texts;
};

/** 출처의 한 줄 요약(데이터라 번역하지 않는다). */
function sourceDetail(source: DatasetSource): string {
  switch (source.kind) {
    case "upload":
      return source.files.join(", ");
    case "huggingface":
      return `${source.repo} · ${source.config} · ${source.split}`;
    case "folder":
      return source.path;
    case "table":
      return source.table;
  }
}

/**
 * 기존 데이터셋 선택과 관리: 고르기(준비 상태 함께) · 새로 · 편집 · 다시 동기화(폴더 · HF) · 삭제.
 * 조사원이 참조 중이면 삭제 버튼을 막고 이유(참조 조사원 이름)를 보인다. 서버가 409 로 막아도 같은 이유를 보인다.
 */
export function DatasetPicker({ datasets, listStatus, selected, required, legacyTable, mode, onSelect, onNew, onEdit, onClose, onBuild, onDeleted, t }: Props) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<RSC | null>(null);
  /** 서버가 409 로 알려 준 참조 조사원(목록 값보다 최신일 수 있다). 다른 데이터셋을 고르면 비운다. */
  const [blockedBy, setBlockedBy] = useState<{ id: number; names: string[] } | null>(null);

  const usedBy = selected === null ? [] : blockedBy?.id === selected.id ? blockedBy.names : selected.usedBy.map((item) => item.name);
  const inUse = usedBy.length > 0;
  const active = isActiveBuild(selected?.latestBuild ?? null);

  const select = (value: string) => {
    setConfirming(false);
    setError(null);
    setBlockedBy(null);
    onSelect(value === "" ? null : Number(value));
  };

  const resync = async () => {
    if (selected === null) return;
    setError(null);
    try {
      onBuild(await datasetsApi.startBuild(selected.id, { resync: true }));
    } catch {
      setError(RSC.DATASETS_PICKER_RESYNC_FAILED_ALERT);
    }
  };

  const remove = async () => {
    if (selected === null) return;
    setConfirming(false);
    try {
      await datasetsApi.remove(selected.id);
      setError(null);
      onDeleted(selected.id);
    } catch (failure) {
      const names = usedByOf(failure);
      if (names !== null) setBlockedBy({ id: selected.id, names: names.map((item) => item.name) });
      else setError(RSC.DATASETS_PICKER_DELETE_FAILED_ALERT);
    }
  };

  return (
    <div className="grid gap-3" data-testid="dataset-picker">
      {legacyTable !== null && (
        <p className="text-sm text-muted" data-testid="dataset-legacy-table">
          {t[RSC.DATASETS_PICKER_LEGACY_MESSAGE]} <code className="font-mono text-fg">{legacyTable}</code>
        </p>
      )}
      <div className="flex flex-wrap items-end gap-2">
        <div className="min-w-56 flex-1">
          <Field label={t[RSC.DATASETS_PICKER_SELECT_LABEL]}>
            <Select data-testid="dataset-select" required={required} disabled={mode !== "view" || datasets === null} value={selected === null ? "" : String(selected.id)} onChange={(event) => select(event.target.value)}>
              <option value="">{t[RSC.DATASETS_PICKER_NONE_TEXT]}</option>
              {(datasets ?? []).map((item) => (
                <option key={item.id} value={String(item.id)}>{`${item.name} — ${t[readinessKeys[item.readiness]]}`}</option>
              ))}
            </Select>
          </Field>
        </div>
        <div role="group" aria-label={t[RSC.DATASETS_PICKER_ACTIONS_LABEL]} className="flex flex-wrap gap-2">
          {mode === "view" ? (
            <>
              <Button type="button" variant="outline" data-testid="dataset-new" onClick={onNew}>{t[RSC.DATASETS_PICKER_NEW_BUTTON]}</Button>
              {selected !== null && <Button type="button" variant="outline" data-testid="dataset-edit" onClick={onEdit}>{t[RSC.DATASETS_PICKER_EDIT_BUTTON]}</Button>}
              {selected !== null && supportsResync(selected.source.kind) && (
                <Button type="button" variant="outline" data-testid="dataset-resync" disabled={active} onClick={() => void resync()}>{t[RSC.DATASETS_PICKER_RESYNC_BUTTON]}</Button>
              )}
              {selected !== null && (
                <Button
                  type="button"
                  variant="outline"
                  className="text-danger"
                  data-testid="dataset-delete"
                  disabled={inUse || active}
                  aria-describedby={inUse ? "dataset-in-use" : undefined}
                  onClick={() => setConfirming(true)}
                >
                  {t[RSC.DATASETS_PICKER_DELETE_BUTTON]}
                </Button>
              )}
            </>
          ) : (
            <Button type="button" variant="outline" data-testid="dataset-close" onClick={onClose}>{t[RSC.DATASETS_PICKER_CLOSE_BUTTON]}</Button>
          )}
        </div>
      </div>
      {listStatus === "loading" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_PICKER_LOADING_STATUS]}</p>}
      {listStatus === "failed" && <p role="alert" className="text-sm text-danger">{t[RSC.DATASETS_PICKER_FAILED_ALERT]}</p>}
      {listStatus === "ready" && datasets?.length === 0 && mode === "view" && <p className="text-sm text-muted">{t[RSC.DATASETS_PICKER_EMPTY_MESSAGE]}</p>}
      {listStatus === "ready" && (datasets?.length ?? 0) > 0 && selected === null && mode === "view" && <p className="text-sm text-muted">{t[RSC.DATASETS_PICKER_CHOOSE_MESSAGE]}</p>}
      {inUse && mode === "view" && (
        <p id="dataset-in-use" className="text-sm text-muted" data-testid="dataset-in-use">
          {t[RSC.DATASETS_PICKER_IN_USE_MESSAGE]} <span className="text-fg">{usedBy.join(", ")}</span>
        </p>
      )}
      {confirming && selected !== null && (
        <div role="alertdialog" aria-labelledby="dataset-delete-confirm" className="flex flex-wrap items-center gap-2 rounded-md border border-danger p-3">
          <p id="dataset-delete-confirm" className="text-sm">{t[RSC.DATASETS_PICKER_DELETE_CONFIRM_MESSAGE]} <span className="font-medium">{selected.name}</span></p>
          <Button type="button" size="sm" className="bg-danger hover:bg-danger/90" data-testid="dataset-delete-confirm" onClick={() => void remove()}>{t[RSC.DATASETS_PICKER_DELETE_CONFIRM_BUTTON]}</Button>
          <Button type="button" size="sm" variant="outline" onClick={() => setConfirming(false)}>{t[RSC.DATASETS_PICKER_DELETE_KEEP_BUTTON]}</Button>
        </div>
      )}
      {error !== null && <p role="alert" className="text-sm text-danger">{t[error]}</p>}
      {selected !== null && mode === "view" && (
        <dl aria-label={t[RSC.DATASETS_PICKER_SUMMARY_LABEL]} data-testid="dataset-summary" className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 rounded-md border border-line bg-surface p-3 text-sm">
          <dt className="text-muted">{t[RSC.DATASETS_PICKER_SOURCE_LABEL]}</dt>
          <dd className="min-w-0 truncate">
            {t[kindKeys[selected.source.kind]]} · <span className="font-mono text-xs">{sourceDetail(selected.source)}</span>
          </dd>
          <dt className="text-muted">{t[RSC.DATASETS_PICKER_MODEL_LABEL]}</dt>
          <dd className="font-mono text-xs">{selected.embedding.model}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_PICKER_DIMENSIONS_LABEL]}</dt>
          <dd className="font-mono text-xs">
            {selected.embedding.dimensions ?? "-"}
            {selected.embedding.mrlDimensions !== null && ` / ${selected.embedding.mrlDimensions}`}
          </dd>
          {selected.license !== null && (
            <>
              <dt className="text-muted">{t[RSC.DATASETS_PICKER_LICENSE_LABEL]}</dt>
              <dd>{selected.license}</dd>
            </>
          )}
          {selected.description !== "" && <dd className="col-span-2 text-muted">{selected.description}</dd>}
        </dl>
      )}
    </div>
  );
}
