import { useEffect, useState, type KeyboardEvent } from "react";
import { Lock, Search } from "lucide-react";
import type { HfAccess, HfSearchItem, HfSplitsResponse, HuggingFaceSource } from "dualcontext_domain/common";
import { Field } from "../../../../components/layout";
import { Input, Select } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { cn } from "../../../../lib/utils";
import { datasetsApi } from "../../client";
import { ApiErrorAlert } from "../../errors";
import { positiveIntOrNull } from "../../embedding/model";
import { accessBlocked, isRepoId, pickSplit, sourceForRepo, splitRows, splitsKey } from "./model";
import { RSC } from "./resource";

type Props = {
  source: HuggingFaceSource | null;
  onChange: (source: HuggingFaceSource) => void;
  /** 분할 정보를 읽으면 라이선스를 데이터셋에 기록한다. */
  onLicense: (license: string | null) => void;
  t: Texts;
};

const accessKeys: Record<HfAccess, RSC> = {
  public: RSC.DATASETS_HF_ACCESS_PUBLIC_STATUS,
  granted: RSC.DATASETS_HF_ACCESS_GRANTED_STATUS,
  pending: RSC.DATASETS_HF_ACCESS_PENDING_STATUS,
  none: RSC.DATASETS_HF_ACCESS_NONE_STATUS
};

const listId = "dataset-hf-results";

/**
 * Hugging Face 출처: 왼쪽 검색 가능한 드롭다운(combobox + listbox, `owner/name` 직접 입력 가능), 오른쪽 접근 · 라이선스 · 변환본 정보,
 * 아래 하위 집합 · 분할 · 행 상한, 「고급」 접기에 revision 고정.
 */
export function HuggingFaceSourcePanel({ source, onChange, onLicense, t }: Props) {
  const [text, setText] = useState(source?.repo ?? "");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const [results, setResults] = useState<{ status: "idle" | "loading" | "ready" | "failed"; items: HfSearchItem[]; error?: unknown }>({ status: "idle", items: [] });
  /** 고른 저장소의 하위 집합 · 분할. 키: 저장소 이름 + 고정 revision 하나(바뀌면 덮어쓴다) · 범위: 이 패널 · 수명: 언마운트까지. */
  const [splits, setSplits] = useState<{ key: string; status: "loading" | "ready" | "failed"; data: HfSplitsResponse | null; error?: unknown } | null>(null);

  // 검색어가 바뀌면 잠깐 기다렸다가 Hub 를 찾는다(고른 저장소 이름 그대로면 찾지 않는다).
  useEffect(() => {
    const q = text.trim();
    if (!open || q.length < 2 || q === source?.repo) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      setResults((current) => ({ status: "loading", items: current.items }));
      datasetsApi
        .hfSearch(q, controller.signal)
        .then((response) => {
          setResults({ status: "ready", items: response.items });
          setActive(-1);
        })
        .catch((error: unknown) => {
          if (!controller.signal.aborted) setResults({ status: "failed", items: [], error });
        });
    }, 300);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [text, open, source?.repo]);

  // 저장소가 정해지면 하위 집합 · 분할을 읽고, 비어 있는 선택을 기본값으로 채운다.
  // 고정 revision 이 있으면 그 commit 기준으로 읽는다(datasets-server 는 지금 main 만 안다). 입력 중 연속 요청을 줄이려고 잠깐 기다린다.
  const repo = source?.repo ?? "";
  const revision = source?.revision;
  const key = splitsKey(repo, revision);
  useEffect(() => {
    if (!isRepoId(repo) || splits?.key === key) return;
    let live = true;
    const timer = setTimeout(() => {
      setSplits({ key, status: "loading", data: null });
      datasetsApi
        .hfSplits(repo, revision)
        .then((data) => {
          if (!live) return;
          setSplits({ key, status: "ready", data });
          onLicense(data.license);
          if (source !== null) onChange({ ...source, ...pickSplit(data, source.config || undefined, source.split || undefined) });
        })
        .catch((error: unknown) => {
          if (live) setSplits({ key, status: "failed", data: null, error });
        });
    }, revision === undefined ? 0 : 400);
    return () => {
      live = false;
      clearTimeout(timer);
    };
    // source 전체를 의존성에 넣으면 분할을 고를 때마다 다시 읽는다: 저장소가 바뀔 때만 읽는다.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const choose = (name: string) => {
    setText(name);
    setOpen(false);
    setActive(-1);
    onChange(sourceForRepo(source, name));
  };

  const keyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setOpen(true);
      const count = results.items.length;
      if (count > 0) setActive((current) => (current + (event.key === "ArrowDown" ? 1 : -1) + count) % count);
    } else if (event.key === "Enter") {
      // 조사원 폼 안이라 Enter 가 폼 저장으로 가지 않게 막는다.
      event.preventDefault();
      const item = results.items[active];
      if (open && item !== undefined) choose(item.id);
      else if (isRepoId(text)) choose(text.trim());
    } else if (event.key === "Escape") {
      setOpen(false);
    }
  };

  const data = splits?.key === key ? splits.data : null;
  const config = data?.configs.find((item) => item.config === source?.config);
  const rows = data !== null && source !== null ? splitRows(data, source.config, source.split) : null;

  return (
    <div className="grid gap-4">
      <div className="grid gap-4 md:grid-cols-2">
        <div className="relative grid content-start gap-1">
          <label htmlFor="dataset-hf-search" className="text-sm text-muted">{t[RSC.DATASETS_HF_SEARCH_LABEL]}</label>
          <div className="relative">
            <Search aria-hidden="true" className="pointer-events-none absolute start-3 top-3 h-4 w-4 text-muted" />
            <Input
              id="dataset-hf-search"
              role="combobox"
              aria-expanded={open}
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={open && active >= 0 ? `${listId}-${active}` : undefined}
              aria-describedby="dataset-hf-search-hint"
              autoComplete="off"
              className="ps-9"
              value={text}
              onChange={(event) => {
                setText(event.target.value);
                setOpen(true);
              }}
              onFocus={() => setOpen(true)}
              onBlur={() => setOpen(false)}
              onKeyDown={keyDown}
            />
          </div>
          <p id="dataset-hf-search-hint" className="text-xs text-muted">{t[RSC.DATASETS_HF_SEARCH_HINT_MESSAGE]}</p>
          {open && text.trim().length >= 2 && text.trim() !== repo && (
            <div className="absolute top-full z-10 mt-1 grid w-full gap-1 rounded-md border border-line bg-canvas p-1 shadow-lg">
              {results.status === "loading" && <p role="status" className="px-2 py-1 text-sm text-muted">{t[RSC.DATASETS_HF_SEARCHING_STATUS]}</p>}
              {results.status === "failed" && <ApiErrorAlert className="px-2 py-1" error={results.error} fallback={t[RSC.DATASETS_HF_SEARCH_FAILED_ALERT]} t={t} />}
              {results.status === "ready" && results.items.length === 0 && <p className="px-2 py-1 text-sm text-muted">{t[RSC.DATASETS_HF_NO_RESULTS_MESSAGE]}</p>}
              <ul id={listId} role="listbox" aria-label={t[RSC.DATASETS_HF_RESULTS_LABEL]} className="grid max-h-64 overflow-y-auto">
                {results.items.map((item, index) => (
                  <li
                    key={item.id}
                    id={`${listId}-${index}`}
                    role="option"
                    aria-selected={index === active}
                    onMouseDown={(event) => {
                      event.preventDefault();
                      choose(item.id);
                    }}
                    className={cn("grid cursor-pointer gap-0.5 rounded px-2 py-1.5 text-sm", index === active ? "bg-surface" : "hover:bg-surface")}
                  >
                    <span className="flex items-center gap-2">
                      <span className="min-w-0 truncate font-mono">{item.id}</span>
                      {item.gated && <span className="rounded border border-line px-1 text-xs text-muted">{t[RSC.DATASETS_HF_GATED_TEXT]}</span>}
                      {item.private && <Lock aria-label={t[RSC.DATASETS_HF_PRIVATE_TEXT]} className="h-3 w-3 text-muted" />}
                    </span>
                    <span className="text-xs text-muted">
                      {t[RSC.DATASETS_HF_DOWNLOADS_LABEL]} {item.downloads.toLocaleString()}
                      {item.license !== null && ` · ${item.license}`}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
        <div className="grid content-start gap-2 rounded-md border border-dashed border-line bg-canvas p-3 text-sm" data-testid="dataset-hf-info">
          {!isRepoId(repo) && <p className="text-muted">{t[RSC.DATASETS_HF_CHOOSE_MESSAGE]}</p>}
          {splits?.status === "loading" && <p role="status" className="text-muted">{t[RSC.DATASETS_HF_LOADING_STATUS]}</p>}
          {splits?.status === "failed" && <ApiErrorAlert error={splits.error} fallback={t[RSC.DATASETS_HF_SPLITS_FAILED_ALERT]} t={t} />}
          {data !== null && (
            <dl aria-label={t[RSC.DATASETS_HF_INFO_LABEL]} className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
              <dt className="text-muted">{t[RSC.DATASETS_HF_ACCESS_LABEL]}</dt>
              <dd data-access={data.access}>{t[accessKeys[data.access]]}{data.gated && ` · ${t[RSC.DATASETS_HF_GATED_TEXT]}`}</dd>
              <dt className="text-muted">{t[RSC.DATASETS_HF_LICENSE_LABEL]}</dt>
              <dd>{data.license ?? t[RSC.DATASETS_HF_LICENSE_NONE_TEXT]}</dd>
              <dt className="text-muted">{t[RSC.DATASETS_HF_PARQUET_LABEL]}</dt>
              <dd>{t[data.parquet ? RSC.DATASETS_HF_PARQUET_YES_TEXT : RSC.DATASETS_HF_PARQUET_NO_TEXT]}</dd>
              {data.revision !== null && (
                <>
                  <dt className="text-muted">{t[RSC.DATASETS_HF_REVISION_LABEL]}</dt>
                  <dd className="font-mono text-xs">{data.revision.slice(0, 12)}</dd>
                </>
              )}
              {rows !== null && (
                <>
                  <dt className="text-muted">{t[RSC.DATASETS_HF_ROWS_LABEL]}</dt>
                  <dd>{rows.toLocaleString()}</dd>
                </>
              )}
            </dl>
          )}
          {data !== null && accessBlocked(data.access) && <p role="alert" className="text-danger">{t[RSC.DATASETS_HF_ACCESS_BLOCKED_ALERT]}</p>}
        </div>
      </div>
      {source !== null && data !== null && (
        <div className="grid gap-3 sm:grid-cols-3">
          <Field label={t[RSC.DATASETS_HF_CONFIG_LABEL]}>
            <Select data-testid="dataset-hf-config" value={source.config} onChange={(event) => onChange({ ...source, ...pickSplit(data, event.target.value) })}>
              {data.configs.map((item) => <option key={item.config} value={item.config}>{item.config}</option>)}
            </Select>
          </Field>
          <Field label={t[RSC.DATASETS_HF_SPLIT_LABEL]}>
            <Select data-testid="dataset-hf-split" value={source.split} onChange={(event) => onChange({ ...source, split: event.target.value })}>
              {(config?.splits ?? []).map((item) => (
                <option key={item.split} value={item.split}>{item.rows === null ? item.split : `${item.split} · ${item.rows.toLocaleString()}`}</option>
              ))}
            </Select>
          </Field>
          <Field label={t[RSC.DATASETS_HF_MAXROWS_LABEL]}>
            <Input
              type="number"
              min={1}
              aria-describedby="dataset-hf-maxrows-hint"
              value={source.maxRows ?? ""}
              onChange={(event) => onChange({ ...source, maxRows: positiveIntOrNull(event.target.value) })}
            />
          </Field>
          <p id="dataset-hf-maxrows-hint" className="text-xs text-muted sm:col-span-3">{t[RSC.DATASETS_HF_MAXROWS_HINT_MESSAGE]}</p>
        </div>
      )}
      {source !== null && isRepoId(source.repo) && (
        <details className="rounded-md border border-line px-3 py-2">
          <summary className="cursor-pointer text-sm text-muted">{t[RSC.DATASETS_HF_ADVANCED_TEXT]}</summary>
          <div className="mt-3 grid gap-1">
            <Field label={t[RSC.DATASETS_HF_PIN_LABEL]}>
              <Input
                className="font-mono"
                value={source.revision ?? ""}
                onChange={(event) => {
                  const { revision: _drop, ...rest } = source;
                  onChange(event.target.value.trim() === "" ? rest : { ...rest, revision: event.target.value.trim() });
                }}
              />
            </Field>
            <p className="text-xs text-muted">{t[RSC.DATASETS_HF_PIN_HINT_MESSAGE]}</p>
          </div>
        </details>
      )}
    </div>
  );
}
