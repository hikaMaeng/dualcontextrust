import type { DatasetMapping, DatasetPreviewResponse } from "dualcontext_domain/common";
import { Select, Textarea } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { DatasetCard } from "../frame";
import { appendColumn, mappingFields, unknownColumns, type MappingField } from "./model";
import { RSC } from "./resource";

type Props = {
  mapping: DatasetMapping | null;
  /** 마지막 미리보기(없으면 아직 모름). */
  preview: DatasetPreviewResponse | null;
  onChange: (mapping: DatasetMapping) => void;
  t: Texts;
};

const labels: Record<MappingField, { label: RSC; hint: RSC }> = {
  title: { label: RSC.DATASETS_MAPPING_TITLE_LABEL, hint: RSC.DATASETS_MAPPING_TITLE_HINT_MESSAGE },
  body: { label: RSC.DATASETS_MAPPING_BODY_LABEL, hint: RSC.DATASETS_MAPPING_BODY_HINT_MESSAGE },
  embedText: { label: RSC.DATASETS_MAPPING_EMBEDTEXT_LABEL, hint: RSC.DATASETS_MAPPING_EMBEDTEXT_HINT_MESSAGE },
  sourceId: { label: RSC.DATASETS_MAPPING_SOURCEID_LABEL, hint: RSC.DATASETS_MAPPING_SOURCEID_HINT_MESSAGE }
};

const clip = (text: string, size: number) => (text.length > size ? `${text.slice(0, size)}…` : text);

/**
 * 카드 2 필드 매핑: 표 형태 출처만. 칸마다 `{열}` 템플릿과 「열 넣기」 선택, 아래에 매핑을 적용한 표본 문서.
 * 자동 추정은 미리보기의 suggestedMapping 을 초안이 받는다(model.adoptPreview).
 */
export function MappingCard({ mapping, preview, onChange, t }: Props) {
  const columns = preview?.columns ?? [];
  const unknown = mapping === null ? [] : unknownColumns(mapping, columns);
  return (
    <DatasetCard id="dataset-mapping" step={2} testId="dataset-card-mapping" title={t[RSC.DATASETS_MAPPING_TITLE_TEXT]} description={t[RSC.DATASETS_MAPPING_DESCRIPTION_MESSAGE]}>
      {preview === null && <p className="text-sm text-muted">{t[RSC.DATASETS_MAPPING_WAITING_MESSAGE]}</p>}
      {preview !== null && !preview.tabular && <p className="text-sm text-muted">{t[RSC.DATASETS_MAPPING_NOT_TABULAR_MESSAGE]}</p>}
      {preview !== null && preview.tabular && mapping !== null && (
        <>
          <div className="grid gap-3 md:grid-cols-2">
            {mappingFields.map((field) => (
              <div key={field} className="grid content-start gap-1">
                <label htmlFor={`dataset-mapping-${field}`} className="text-sm text-muted">{t[labels[field].label]}</label>
                <Textarea
                  id={`dataset-mapping-${field}`}
                  data-testid={`dataset-mapping-${field}`}
                  aria-describedby={`dataset-mapping-${field}-hint`}
                  className="min-h-16 text-xs"
                  value={mapping[field]}
                  onChange={(event) => onChange({ ...mapping, [field]: event.target.value })}
                />
                <div className="flex items-center justify-between gap-2">
                  <p id={`dataset-mapping-${field}-hint`} className="text-xs text-muted">{t[labels[field].hint]}</p>
                  <Select
                    aria-label={`${t[RSC.DATASETS_MAPPING_INSERT_LABEL]} ${t[labels[field].label]}`}
                    className="h-8 w-auto py-0 text-xs"
                    value=""
                    onChange={(event) => event.target.value !== "" && onChange({ ...mapping, [field]: appendColumn(mapping[field], event.target.value) })}
                  >
                    <option value="">{t[RSC.DATASETS_MAPPING_INSERT_PLACEHOLDER_TEXT]}</option>
                    {columns.map((column) => <option key={column} value={column}>{column}</option>)}
                  </Select>
                </div>
              </div>
            ))}
          </div>
          {unknown.length > 0 && (
            <p role="alert" className="text-sm text-danger">
              {t[RSC.DATASETS_MAPPING_UNKNOWN_ALERT]} <span className="font-mono">{unknown.join(", ")}</span>
            </p>
          )}
          {preview.documents.length > 0 && (
            <ol aria-label={t[RSC.DATASETS_MAPPING_DOCUMENTS_LABEL]} data-testid="dataset-mapping-documents" className="grid gap-2">
              {preview.documents.slice(0, 3).map((document) => (
                <li key={document.docId} className="grid gap-1 rounded-md border border-line bg-canvas p-3 text-sm">
                  <span className="font-medium">{document.title}</span>
                  <span className="whitespace-pre-wrap text-xs text-muted">{clip(document.body, 400)}</span>
                  {document.embedText !== document.body && (
                    <span className="whitespace-pre-wrap text-xs">
                      <span className="text-muted">{t[RSC.DATASETS_MAPPING_EMBEDTEXT_PREVIEW_LABEL]} </span>
                      {clip(document.embedText, 200)}
                    </span>
                  )}
                </li>
              ))}
            </ol>
          )}
        </>
      )}
    </DatasetCard>
  );
}
