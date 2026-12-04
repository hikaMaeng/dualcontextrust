import { useState, type DragEvent } from "react";
import { CloudUpload, X } from "lucide-react";
import type { UploadSource } from "dualcontext_domain/common";
import type { Texts } from "../../../../i18n";
import { cn } from "../../../../lib/utils";
import { datasetsApi, isUploadInUse } from "../../client";
import { errorText } from "../../errors";
import { acceptedExtensions, formatBytes, uploadProblem, uploadTarget, withoutFile, withUploaded } from "./model";
import { RSC } from "./resource";

type Props = {
  source: UploadSource | null;
  maxFileBytes: number;
  onChange: (source: UploadSource) => void;
  t: Texts;
};

type QueueStatus = "uploading" | "done" | "failed" | "unsupported" | "too-large";

const statusKeys: Record<QueueStatus, RSC> = {
  uploading: RSC.DATASETS_UPLOAD_UPLOADING_STATUS,
  done: RSC.DATASETS_UPLOAD_DONE_STATUS,
  failed: RSC.DATASETS_UPLOAD_FAILED_ALERT,
  unsupported: RSC.DATASETS_UPLOAD_UNSUPPORTED_ALERT,
  "too-large": RSC.DATASETS_UPLOAD_TOO_LARGE_ALERT
};

/**
 * 업로드 출처: 왼쪽 올린 파일 목록, 오른쪽 점선 끌어놓기 영역(지원 형식 표기). 파일은 하나씩 원시 본문으로 올리고
 * 첫 응답의 uploadId 로 나머지를 같은 업로드에 더한다. 목록의 「삭제」는 서버 파일을 지우고 목록에서 뺀다. 저장된 데이터셋이 그 업로드를 쓰면(409)
 * 서버 파일은 남기고 목록에서만 뺀다(저장하기 전까지 그 데이터셋이 그대로 읽을 수 있게).
 */
export function UploadSourcePanel({ source, maxFileBytes, onChange, t }: Props) {
  const [over, setOver] = useState(false);
  /**
   * 이번 화면에서 올리려 한 파일의 상태(진행 · 실패 이유). 키: 원래 파일 이름 · 범위: 이 패널 · 수명: 패널이 사라질 때까지 ·
   * 상한: 사용자가 고른 파일 수 · 비우는 주체: 언마운트(서버에 올라간 목록은 source.files 가 정본이다).
   */
  const [queue, setQueue] = useState<{ name: string; size: number; status: QueueStatus; error?: unknown }[]>([]);

  /**
   * 마지막 삭제 결과(목록 아래 한 줄). 키: 파일 이름 · 범위: 이 패널 · 수명: 다음 삭제 · 업로드까지 · 상한: 하나 · 비우는 주체: 다음 삭제 · 파일 더하기.
   */
  const [removal, setRemoval] = useState<{ name: string; kept: boolean; error?: unknown } | null>(null);
  /** 지우는 중인 파일 이름(같은 버튼을 두 번 누르지 않게). 범위 · 수명: 요청 하나, 비우는 주체: 요청이 끝날 때. */
  const [removing, setRemoving] = useState<string | null>(null);

  const removeFile = async (name: string) => {
    if (source === null) return;
    setRemoving(name);
    try {
      await datasetsApi.deleteUploadFile(source.uploadId, name);
      setRemoval(null);
      onChange(withoutFile(source, name));
    } catch (error) {
      if (isUploadInUse(error)) {
        setRemoval({ name, kept: true });
        onChange(withoutFile(source, name));
      } else setRemoval({ name, kept: false, error });
    } finally {
      setRemoving(null);
    }
  };

  const mark = (name: string, size: number, status: QueueStatus, error?: unknown) =>
    setQueue((current) => [...current.filter((item) => item.name !== name), { name, size, status, ...(error !== undefined ? { error } : {}) }]);

  const addFiles = async (files: File[]) => {
    setRemoval(null);
    let current = source;
    for (const file of files) {
      const problem = uploadProblem(file, maxFileBytes);
      if (problem !== null) {
        mark(file.name, file.size, problem);
        continue;
      }
      mark(file.name, file.size, "uploading");
      try {
        const response = await datasetsApi.upload(file, file.name, uploadTarget(current));
        current = withUploaded(current, response.uploadId, response.file.name);
        onChange(current);
        mark(file.name, file.size, "done");
      } catch (error) {
        // 서버 코드(413 too-large · 415 unsupported-format · 507 insufficient-storage · 400 invalid-name 등)는 문구로 바꿔 보인다.
        mark(file.name, file.size, "failed", error);
      }
    }
  };

  const drop = (event: DragEvent) => {
    event.preventDefault();
    setOver(false);
    void addFiles([...event.dataTransfer.files]);
  };

  const pending = queue.filter((item) => item.status !== "done");

  return (
    <div className="grid gap-4 md:grid-cols-2">
      <div className="grid content-start gap-2">
        <ul aria-label={t[RSC.DATASETS_UPLOAD_FILES_LABEL]} data-testid="dataset-upload-files" className="grid gap-1">
          {(source?.files ?? []).map((name) => (
            <li key={name} className="flex items-center justify-between gap-2 rounded-md border border-line bg-canvas px-3 py-2 text-sm">
              <span className="min-w-0 truncate font-mono">{name}</span>
              <button
                type="button"
                aria-label={`${t[RSC.DATASETS_UPLOAD_DELETE_BUTTON]} ${name}`}
                data-testid="dataset-upload-delete"
                disabled={removing !== null}
                onClick={() => void removeFile(name)}
                className="rounded p-1 text-muted hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-50"
              >
                <X aria-hidden="true" className="h-4 w-4" />
              </button>
            </li>
          ))}
        </ul>
        {(source?.files.length ?? 0) === 0 && <p className="text-sm text-muted">{t[RSC.DATASETS_UPLOAD_EMPTY_MESSAGE]}</p>}
        {removal !== null &&
          (removal.kept ? (
            <p role="status" data-testid="dataset-upload-removal" data-removal="kept" className="text-sm text-muted">
              <span className="font-mono">{removal.name}</span> · {t[RSC.DATASETS_UPLOAD_KEPT_STATUS]}
            </p>
          ) : (
            <p role="alert" data-testid="dataset-upload-removal" data-removal="failed" className="text-sm text-danger">
              <span className="font-mono">{removal.name}</span> · {errorText(removal.error, t[RSC.DATASETS_UPLOAD_DELETE_FAILED_ALERT], t)}
            </p>
          ))}
        {pending.length > 0 && (
          <ul className="grid gap-1 text-sm">
            {pending.map((item) => (
              <li key={item.name} data-upload-status={item.status} role={item.status === "uploading" ? "status" : "alert"} className={cn("flex justify-between gap-2", item.status === "uploading" ? "text-muted" : "text-danger")}>
                <span className="min-w-0 truncate font-mono">{item.name}</span>
                <span className="shrink-0">{item.status === "failed" ? errorText(item.error, t[statusKeys.failed], t) : t[statusKeys[item.status]]} · {formatBytes(item.size)}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
      <label
        data-testid="dataset-upload-dropzone"
        onDragOver={(event) => {
          event.preventDefault();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={drop}
        className={cn(
          "flex min-h-40 cursor-pointer flex-col items-center justify-center gap-2 rounded-lg border-2 border-dashed p-6 text-center transition-colors focus-within:ring-2 focus-within:ring-accent",
          over ? "border-accent bg-accent/10" : "border-line bg-canvas hover:border-muted"
        )}
      >
        <CloudUpload aria-hidden="true" className="h-8 w-8 text-muted" />
        <span className="text-sm">{t[RSC.DATASETS_UPLOAD_DROP_TEXT]}</span>
        <span className="text-xs text-muted">{t[RSC.DATASETS_UPLOAD_FORMATS_TEXT]}</span>
        <input
          type="file"
          multiple
          accept={acceptedExtensions}
          aria-label={t[RSC.DATASETS_UPLOAD_CHOOSE_LABEL]}
          className="sr-only"
          onChange={(event) => {
            const files = [...(event.target.files ?? [])];
            event.target.value = "";
            void addFiles(files);
          }}
        />
      </label>
    </div>
  );
}
