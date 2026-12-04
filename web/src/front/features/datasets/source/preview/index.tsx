import type { Texts } from "../../../../i18n";
import type { PreviewState } from "../../model";
import { ApiErrorAlert } from "../../errors";
import { PreviewWarnings } from "../../warnings";
import { formatBytes } from "../upload/model";
import { RSC } from "./resource";

/** 표본 칸의 값을 한 줄 글로(긴 값은 자른다). */
function cell(value: unknown): string {
  const text = value === null || value === undefined ? "" : typeof value === "string" ? value : JSON.stringify(value);
  return text.length > 120 ? `${text.slice(0, 120)}…` : text;
}

/** 데이터 카드 아래의 미리보기: 파일 · 행 수, 표본 행(표 형태) 또는 파일 목록, 출처 관련 안내. */
export function SourcePreview({ preview, t }: { preview: PreviewState; t: Texts }) {
  const data = preview.status === "idle" ? null : preview.data;
  return (
    <div className="grid min-w-0 gap-2" data-testid="dataset-source-preview">
      <h4 className="text-sm font-medium">{t[RSC.DATASETS_PREVIEW_TITLE_TEXT]}</h4>
      {preview.status === "idle" && <p className="text-sm text-muted">{t[RSC.DATASETS_PREVIEW_IDLE_MESSAGE]}</p>}
      {preview.status === "loading" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_PREVIEW_LOADING_STATUS]}</p>}
      {preview.status === "failed" && <ApiErrorAlert error={preview.error} fallback={t[RSC.DATASETS_PREVIEW_FAILED_ALERT]} t={t} />}
      {data !== null && (
        <>
          <dl aria-label={t[RSC.DATASETS_PREVIEW_SUMMARY_LABEL]} className="flex flex-wrap gap-x-6 gap-y-1 text-sm">
            <div className="flex gap-2">
              <dt className="text-muted">{t[RSC.DATASETS_PREVIEW_FILES_COUNT_LABEL]}</dt>
              <dd>{data.totalFiles?.toLocaleString() ?? t[RSC.DATASETS_PREVIEW_UNKNOWN_TEXT]}</dd>
            </div>
            <div className="flex gap-2">
              <dt className="text-muted">{t[RSC.DATASETS_PREVIEW_ROWS_COUNT_LABEL]}</dt>
              <dd>{data.totalRows?.toLocaleString() ?? t[RSC.DATASETS_PREVIEW_UNKNOWN_TEXT]}</dd>
            </div>
          </dl>
          <PreviewWarnings warnings={data.warnings} only={["unsupported-files", "file-too-large", "too-many-files", "gated-dataset", "no-parquet", "truncated-preview"]} t={t} />
          {data.tabular && data.columns.length > 0 && (
            <div className="max-h-72 overflow-auto rounded-md border border-line">
              <table aria-label={t[RSC.DATASETS_PREVIEW_ROWS_LABEL]} data-testid="dataset-preview-rows" className="w-full text-left text-xs">
                <thead className="sticky top-0 bg-canvas">
                  <tr>
                    {data.columns.map((column) => <th key={column} scope="col" className="border-b border-line px-2 py-1 font-mono font-medium">{column}</th>)}
                  </tr>
                </thead>
                <tbody>
                  {data.rows.slice(0, 10).map((row, index) => (
                    <tr key={index} className="border-b border-line last:border-0">
                      {data.columns.map((column) => <td key={column} className="max-w-64 truncate px-2 py-1 align-top">{cell(row[column])}</td>)}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {data.files.length > 0 && (
            <ul aria-label={t[RSC.DATASETS_PREVIEW_FILES_LABEL]} data-testid="dataset-preview-files" className="grid max-h-48 gap-0.5 overflow-y-auto text-xs">
              {data.files.map((file) => (
                <li key={file.path} className="flex justify-between gap-3 font-mono">
                  <span className="min-w-0 truncate">{file.path}</span>
                  <span className="shrink-0 text-muted">{file.format ?? "?"} · {formatBytes(file.size)}</span>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
