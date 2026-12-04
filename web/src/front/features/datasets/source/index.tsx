import type { DatasetSourceKind } from "dualcontext_domain/common";
import { Field } from "../../../components/layout";
import { Input } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { positiveIntOrNull } from "../embedding/model";
import { DatasetCard } from "../frame";
import { kindKeys, sourceKinds } from "../labels";
import { withKind, withSource, withTable, type DatasetDraft, type PreviewState } from "../model";
import { SegmentedTabs } from "../tabs";
import { FolderSourcePanel } from "./folder";
import { HuggingFaceSourcePanel } from "./huggingface";
import { SourcePreview } from "./preview";
import { RSC } from "./resource";
import { TableSourcePanel } from "./table";
import { UploadSourcePanel } from "./upload";

type Props = {
  draft: DatasetDraft;
  update: (change: (draft: DatasetDraft) => DatasetDraft) => void;
  preview: PreviewState;
  t: Texts;
};

const megabyte = 1024 * 1024;

/** 카드 1 데이터: 우상단 출처 전환 탭(업로드 · Hugging Face · 폴더 · 기존 테이블), 출처별 패널, 미리보기, 「고급」 상한. */
export function SourceCard({ draft, update, preview, t }: Props) {
  const { sources, limits } = draft;
  return (
    <DatasetCard
      id="dataset-source"
      step={1}
      testId="dataset-card-source"
      title={t[RSC.DATASETS_SOURCE_TITLE_TEXT]}
      description={t[RSC.DATASETS_SOURCE_DESCRIPTION_MESSAGE]}
      actions={
        <SegmentedTabs<DatasetSourceKind>
          label={t[RSC.DATASETS_SOURCE_TABS_LABEL]}
          idPrefix="dataset-source"
          items={sourceKinds.map((kind) => ({ id: kind, label: t[kindKeys[kind]] }))}
          value={draft.kind}
          onChange={(kind) => update((current) => withKind(current, kind))}
        />
      }
    >
      <div role="tabpanel" id={`dataset-source-panel-${draft.kind}`} aria-labelledby={`dataset-source-tab-${draft.kind}`}>
        {draft.kind === "upload" && (
          <UploadSourcePanel source={sources.upload} maxFileBytes={limits.maxFileBytes} onChange={(source) => update((current) => withSource(current, source))} t={t} />
        )}
        {draft.kind === "huggingface" && (
          <HuggingFaceSourcePanel
            source={sources.huggingface}
            onChange={(source) => update((current) => withSource(current, source))}
            onLicense={(license) => update((current) => (current.license === license ? current : { ...current, license }))}
            t={t}
          />
        )}
        {draft.kind === "folder" && <FolderSourcePanel source={sources.folder} onChange={(source) => update((current) => withSource(current, source))} t={t} />}
        {draft.kind === "table" && <TableSourcePanel source={sources.table} onSelect={(info) => update((current) => withTable(current, info))} t={t} />}
      </div>
      {draft.kind !== "table" && <SourcePreview preview={preview} t={t} />}
      <details className="rounded-md border border-line px-3 py-2">
        <summary className="cursor-pointer text-sm text-muted">{t[RSC.DATASETS_SOURCE_ADVANCED_TEXT]}</summary>
        <div className="mt-3 grid gap-3 sm:grid-cols-3">
          <Field label={t[RSC.DATASETS_SOURCE_MAXFILEMB_LABEL]}>
            <Input
              type="number"
              min={1}
              value={Math.round(limits.maxFileBytes / megabyte)}
              onChange={(event) => {
                const mb = positiveIntOrNull(event.target.value);
                if (mb !== null) update((current) => ({ ...current, limits: { ...current.limits, maxFileBytes: mb * megabyte } }));
              }}
            />
          </Field>
          <Field label={t[RSC.DATASETS_SOURCE_MAXCHUNKS_LABEL]}>
            <Input
              type="number"
              min={1}
              value={limits.maxChunks}
              onChange={(event) => {
                const value = positiveIntOrNull(event.target.value);
                if (value !== null) update((current) => ({ ...current, limits: { ...current.limits, maxChunks: value } }));
              }}
            />
          </Field>
          <Field label={t[RSC.DATASETS_SOURCE_MAXFOLDERFILES_LABEL]}>
            <Input
              type="number"
              min={1}
              value={limits.maxFolderFiles}
              onChange={(event) => {
                const value = positiveIntOrNull(event.target.value);
                if (value !== null) update((current) => ({ ...current, limits: { ...current.limits, maxFolderFiles: value } }));
              }}
            />
          </Field>
        </div>
      </details>
    </DatasetCard>
  );
}
