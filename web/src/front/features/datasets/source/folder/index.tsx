import { useEffect, useState } from "react";
import { FileText, Folder } from "lucide-react";
import type { DatasetFolderListing, FolderSource } from "dualcontext_domain/common";
import { Field } from "../../../../components/layout";
import { Button } from "../../../../components/ui/button";
import { Textarea } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { datasetsApi } from "../../client";
import { ApiErrorAlert } from "../../errors";
import { formatBytes } from "../upload/model";
import { breadcrumbs, globLines, globText, parentPath } from "./model";
import { RSC } from "./resource";

type Props = {
  source: FolderSource | null;
  onChange: (source: FolderSource) => void;
  t: Texts;
};

/**
 * 폴더 출처: 왼쪽 볼륨 폴더 탐색(경로 조각 · 상위 · 폴더 목록)과 「이 폴더 사용」, 오른쪽 포함 · 제외 glob.
 * 경로는 데이터 볼륨 상대 경로이며 허용 범위 검사는 서버가 한다(pgdata 는 목록에 나오지 않는다).
 */
export function FolderSourcePanel({ source, onChange, t }: Props) {
  const [path, setPath] = useState(source?.path ?? "");
  const [listing, setListing] = useState<{ status: "loading" | "ready" | "failed"; data: DatasetFolderListing | null; error?: unknown }>({ status: "loading", data: null });
  // glob 입력은 글 그대로 들고 있어야 줄바꿈을 칠 수 있다(목록으로 바꾸면 끝 빈 줄이 사라진다).
  const [include, setInclude] = useState(globText(source?.include ?? []));
  const [exclude, setExclude] = useState(globText(source?.exclude ?? []));

  useEffect(() => {
    let live = true;
    setListing((current) => ({ status: "loading", data: current.data }));
    datasetsApi
      .folders(path)
      .then((data) => live && setListing({ status: "ready", data }))
      .catch((error: unknown) => live && setListing({ status: "failed", data: null, error }));
    return () => {
      live = false;
    };
  }, [path]);

  const use = (target: string) => onChange({ kind: "folder", path: target, include: globLines(include), exclude: globLines(exclude) });

  return (
    <div className="grid gap-4 md:grid-cols-2">
      <div className="grid content-start gap-2" role="group" aria-label={t[RSC.DATASETS_FOLDER_BROWSER_LABEL]}>
        <nav className="flex flex-wrap items-center gap-1 text-sm">
          <Button type="button" variant="ghost" size="sm" onClick={() => setPath("")}>{t[RSC.DATASETS_FOLDER_ROOT_BUTTON]}</Button>
          {breadcrumbs(path).map((crumb) => (
            <span key={crumb.path} className="flex items-center gap-1">
              <span aria-hidden="true" className="text-muted">/</span>
              <Button type="button" variant="ghost" size="sm" className="font-mono" onClick={() => setPath(crumb.path)}>{crumb.name}</Button>
            </span>
          ))}
        </nav>
        <div className="flex flex-wrap gap-2">
          <Button type="button" variant="outline" size="sm" disabled={path === ""} onClick={() => setPath(parentPath(path))}>{t[RSC.DATASETS_FOLDER_UP_BUTTON]}</Button>
          <Button type="button" size="sm" data-testid="dataset-folder-use" disabled={path === ""} onClick={() => use(path)}>{t[RSC.DATASETS_FOLDER_USE_BUTTON]}</Button>
        </div>
        {listing.status === "loading" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_FOLDER_LOADING_STATUS]}</p>}
        {listing.status === "failed" && <ApiErrorAlert error={listing.error} fallback={t[RSC.DATASETS_FOLDER_FAILED_ALERT]} t={t} />}
        {listing.data !== null && (
          <ul aria-label={t[RSC.DATASETS_FOLDER_ENTRIES_LABEL]} data-testid="dataset-folder-entries" className="grid max-h-64 gap-0.5 overflow-y-auto rounded-md border border-line bg-canvas p-1">
            {listing.data.entries.map((entry) => (
              <li key={entry.path}>
                {entry.kind === "dir" ? (
                  <button
                    type="button"
                    onClick={() => setPath(entry.path)}
                    className="flex w-full items-center gap-2 rounded px-2 py-1 text-start text-sm hover:bg-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <Folder aria-hidden="true" className="h-4 w-4 text-muted" />
                    <span className="min-w-0 truncate font-mono">{entry.name}</span>
                  </button>
                ) : (
                  <span className="flex items-center gap-2 px-2 py-1 text-sm text-muted">
                    <FileText aria-hidden="true" className="h-4 w-4" />
                    <span className="min-w-0 flex-1 truncate font-mono">{entry.name}</span>
                    {entry.size !== undefined && <span className="shrink-0 text-xs">{formatBytes(entry.size)}</span>}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
        {listing.data !== null && listing.data.entries.length === 0 && <p className="text-sm text-muted">{t[RSC.DATASETS_FOLDER_EMPTY_MESSAGE]}</p>}
        {listing.data?.truncated === true && <p className="text-sm text-muted">{t[RSC.DATASETS_FOLDER_TRUNCATED_MESSAGE]}</p>}
      </div>
      <div className="grid content-start gap-3">
        <div className="grid gap-1 text-sm">
          <span className="text-muted">{t[RSC.DATASETS_FOLDER_SELECTED_LABEL]}</span>
          {source !== null && source.path !== "" ? (
            <code data-testid="dataset-folder-selected" className="rounded-md border border-line bg-canvas px-3 py-2">{source.path}</code>
          ) : (
            <p className="text-muted">{t[RSC.DATASETS_FOLDER_NONE_MESSAGE]}</p>
          )}
        </div>
        <Field label={t[RSC.DATASETS_FOLDER_INCLUDE_LABEL]}>
          <Textarea
            className="min-h-16"
            value={include}
            onChange={(event) => {
              setInclude(event.target.value);
              if (source !== null) onChange({ ...source, include: globLines(event.target.value) });
            }}
          />
        </Field>
        <Field label={t[RSC.DATASETS_FOLDER_EXCLUDE_LABEL]}>
          <Textarea
            className="min-h-16"
            value={exclude}
            onChange={(event) => {
              setExclude(event.target.value);
              if (source !== null) onChange({ ...source, exclude: globLines(event.target.value) });
            }}
          />
        </Field>
        <p className="text-xs text-muted">{t[RSC.DATASETS_FOLDER_GLOB_HINT_MESSAGE]}</p>
      </div>
    </div>
  );
}
