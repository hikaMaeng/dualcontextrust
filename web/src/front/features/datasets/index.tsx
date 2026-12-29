import { memo, useCallback, useMemo, useEffect, useState } from "react";
import type { Dataset, DatasetBuild } from "dualcontext_domain/common";
import { Field } from "../../components/layout";
import { Input } from "../../components/ui/input";
import type { Texts } from "../../i18n";
import { BuildCard } from "./build";
import { ChunkingCard } from "./chunking";
import { datasetsApi } from "./client";
import { EmbeddingCard } from "./embedding";
import { MappingCard } from "./mapping";
import {
  adoptPreview,
  blankDraft,
  draftAfterSave,
  draftFromDataset,
  draftProblems,
  isDirty,
  previewRequest,
  toInput,
  upsertDataset,
  withBuild,
  type DatasetDraft,
  type PreviewState,
  type SectionMode
} from "./model";
import { DatasetPicker } from "./picker";
import { RSC } from "./resource";
import { SourceCard } from "./source";

/**
 * 조사원 폼(타입 「벡터 데이터」 = pgvector)에 끼우는 데이터셋 영역(담당 G). Unsloth Studio 처럼 카드가 위에서 아래로 이어진다:
 * 1 데이터(source/{upload,huggingface,folder,table}) → 2 필드 매핑(mapping) → 3 청킹(chunking) → 4 임베딩(embedding) → 5 만들기(build).
 * 위의 picker 가 기존 데이터셋 선택 · 새로 · 편집 · 다시 동기화 · 삭제를 맡는다. 고른 결과는 onChange 로 datasetId 하나만 폼에 돌려준다(검색 옵션은 폼의 config 에 남는다).
 * 옛 테이블 조사원(legacyTable)은 표 이름만 읽기 전용으로 보이고, 저장된 컬럼 값은 폼 모델(pgExtra)이 보존한다.
 * 조사원 폼 안이므로 모든 버튼은 type="button" 이고 Enter 로 폼이 저장되지 않게 입력란이 막는다.
 * API: dualcontext_domain 의 dataset/api.ts 계약(/datasets, /datasets/preview, /dataset-uploads, /dataset-folders, /dataset-tables, /hf/*).
 */
export type DatasetSectionProps = {
  /** 조사원 config.datasetId. 없으면 null. */
  datasetId: number | null;
  required?: boolean;
  /** 옛 테이블 조사원이면 config.table, 아니면 null. */
  legacyTable: string | null;
  onChange: (datasetId: number | null) => void;
  t: Texts;
};

/** 미리보기 요청을 보내기 전 기다리는 시간(입력 중 연속 요청을 줄인다). */
const previewDelayMs = 500;

export const DatasetSection = memo(function DatasetSection({ datasetId, required, legacyTable, onChange, t }: DatasetSectionProps) {
  /** 데이터셋 목록. 키: 데이터셋 id · 범위: 이 영역 · 수명: 폼이 열려 있는 동안 · 상한: 서버 목록 크기 · 비우는 주체: 언마운트. */
  const [datasets, setDatasets] = useState<Dataset[] | null>(null);
  const [listStatus, setListStatus] = useState<"loading" | "ready" | "failed">("loading");
  const [mode, setMode] = useState<SectionMode>("view");
  const [draft, setDraft] = useState<DatasetDraft>(blankDraft);
  const [preview, setPreview] = useState<PreviewState>({ status: "idle" });

  useEffect(() => {
    let live = true;
    datasetsApi
      .list()
      .then((list) => {
        if (!live) return;
        setDatasets(list);
        setListStatus("ready");
      })
      .catch(() => live && setListStatus("failed"));
    return () => {
      live = false;
    };
  }, []);

  // 편집 중이면 출처 · 매핑 · 청킹이 바뀔 때마다(잠깐 기다렸다가) 미리보기 하나를 받아 세 카드가 함께 쓴다.
  const request = mode === "view" ? null : previewRequest(draft);
  const requestKey = request === null ? "" : JSON.stringify(request);
  useEffect(() => {
    if (request === null) {
      setPreview({ status: "idle" });
      return;
    }
    const controller = new AbortController();
    const timer = setTimeout(() => {
      setPreview((current) => ({ status: "loading", data: current.status === "idle" ? null : current.data }));
      datasetsApi
        .preview(request, controller.signal)
        .then((data) => {
          if (controller.signal.aborted) return;
          setPreview({ status: "ready", data });
          setDraft((current) => adoptPreview(current, data));
        })
        .catch((error: unknown) => {
          if (!controller.signal.aborted) setPreview((current) => ({ status: "failed", data: current.status === "idle" ? null : current.data, error }));
        });
    }, previewDelayMs);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
    // 요청 내용(requestKey)이 같으면 다시 보내지 않는다.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requestKey]);

  const update = useCallback((change: (current: DatasetDraft) => DatasetDraft) => setDraft(change), []);
  const onBuild = useCallback((build: DatasetBuild) => setDatasets((list) => (list === null ? list : withBuild(list, build))), []);
  const onRefresh = useCallback(async (id: number) => {
    try {
      const fresh = await datasetsApi.get(id);
      setDatasets((list) => upsertDataset(list ?? [], fresh));
    } catch {
      // 다음 목록 읽기 때 맞춰진다.
    }
  }, []);

  const selected = datasets?.find((item) => item.id === datasetId) ?? null;
  const saved = draft.id === null ? null : (datasets?.find((item) => item.id === draft.id) ?? null);
  const previewData = preview.status === "idle" ? null : preview.data;
  const problems = draftProblems(draft, previewData?.tabular ?? null);

  const save = async (): Promise<Dataset> => {
    const input = toInput(draft);
    if (input === null) throw new Error("dataset source is not complete");
    const result = draft.id === null ? await datasetsApi.create(input) : await datasetsApi.update(draft.id, input);
    setDatasets((list) => upsertDataset(list ?? [], result));
    setDraft((current) => draftAfterSave(current, result));
    setMode("edit");
    onChange(result.id);
    return result;
  };

  const picker = useMemo(() => (
    <DatasetPicker
      required={required}
      datasets={datasets}
      listStatus={listStatus}
      selected={selected}
      legacyTable={datasetId === null ? legacyTable : null}
      mode={mode}
      onSelect={onChange}
      onNew={() => {
        setDraft(blankDraft());
        setMode("new");
      }}
      onEdit={() => {
        if (selected === null) return;
        setDraft(draftFromDataset(selected));
        setMode("edit");
      }}
      onClose={() => setMode("view")}
      onBuild={onBuild}
      onDeleted={(id) => {
        setDatasets((list) => (list === null ? list : list.filter((item) => item.id !== id)));
        if (id === datasetId) onChange(null);
      }}
      t={t}
    />
  ), [required, datasets, listStatus, selected, datasetId, legacyTable, mode, onChange, onBuild, t]);

  const source = useMemo(() => (
    <SourceCard draft={draft} update={update} preview={preview} t={t} />
  ), [draft.kind, draft.sources, draft.limits, preview, update, t]);

  const mapping = useMemo(() => (
    <MappingCard mapping={draft.mapping} preview={previewData} onChange={(mapping) => update((current) => ({ ...current, mapping }))} t={t} />
  ), [draft.mapping, previewData, update, t]);

  const chunking = useMemo(() => (
    <ChunkingCard
      chunking={draft.chunking}
      kind={draft.kind}
      embeddingModel={draft.embedding.model}
      preview={preview}
      onChange={(chunking) => update((current) => ({ ...current, chunking }))}
      t={t}
    />
  ), [draft.chunking, draft.kind, draft.embedding.model, preview, update, t]);

  const embedding = useMemo(() => (
    <EmbeddingCard embedding={draft.embedding} kind={draft.kind} onChange={(embedding) => update((current) => ({ ...current, embedding }))} t={t} />
  ), [draft.embedding, draft.kind, update, t]);

  return (
    <fieldset
      data-testid="researcher-dataset"
      className="grid min-w-0 gap-4 rounded-md border border-line p-3"
      onKeyDown={(event) => {
        // 조사원 폼 안이다: 데이터셋 입력란의 Enter 가 조사원 저장으로 가지 않게 한다.
        if (event.key === "Enter" && event.target instanceof HTMLInputElement) event.preventDefault();
      }}
    >
      <legend className="px-1 text-sm text-muted">{t[RSC.DATASETS_SECTION_TITLE_TEXT]}</legend>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.DATASETS_SECTION_INTRO_MESSAGE]}</p>
      {picker}
      {mode === "view" && selected !== null && (
        <BuildCard dataset={selected} editing={false} dirty={false} problems={[]} estimatedChunks={null} onSave={save} onBuild={onBuild} onRefresh={onRefresh} t={t} />
      )}
      {mode !== "view" && (
        <div role="group" aria-label={t[RSC.DATASETS_SECTION_CARDS_LABEL]} data-testid="dataset-editor" data-mode={mode} className="grid min-w-0 gap-4">
          {source}
          {mapping}
          {chunking}
          {embedding}
          <BuildCard
            dataset={saved}
            editing
            dirty={isDirty(draft, saved)}
            problems={problems}
            estimatedChunks={previewData?.estimatedChunks ?? null}
            onSave={save}
            onBuild={onBuild}
            onRefresh={onRefresh}
            t={t}
          >
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label={t[RSC.DATASETS_SECTION_NAME_LABEL]}>
                <Input data-testid="dataset-name" value={draft.name} onChange={(event) => update((current) => ({ ...current, name: event.target.value }))} />
              </Field>
              <Field label={t[RSC.DATASETS_SECTION_DESCRIPTION_LABEL]}>
                <Input value={draft.description} onChange={(event) => update((current) => ({ ...current, description: event.target.value }))} />
              </Field>
            </div>
          </BuildCard>
        </div>
      )}
    </fieldset>
  );
});
