import { useState } from "react";
import type { DatasetSearchResponse } from "dualcontext_domain/common";
import { Button } from "../../../../components/ui/button";
import { Input } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { RSC as SHARED } from "../../../../resource";
import { datasetsApi } from "../../client";
import { scoreText } from "../model";
import { RSC } from "./resource";

const clip = (text: string, size: number) => (text.length > size ? `${text.slice(0, size)}…` : text);

/** 활성 빌드의 시험 검색. 점수(코사인)를 보고 조사원의 관련도 기준(minScore)을 정하게 한다. */
export function TestSearch({ datasetId, t }: { datasetId: number; t: Texts }) {
  const [query, setQuery] = useState("");
  const [topK, setTopK] = useState("5");
  const [result, setResult] = useState<{ status: "idle" | "running" | "failed" } | { status: "done"; data: DatasetSearchResponse }>({ status: "idle" });

  const run = async () => {
    if (query.trim() === "") return;
    setResult({ status: "running" });
    try {
      const data = await datasetsApi.search(datasetId, { query: query.trim(), topK: Math.min(20, Math.max(1, Number(topK) || 5)) });
      setResult({ status: "done", data });
    } catch {
      setResult({ status: "failed" });
    }
  };

  return (
    <div className="grid gap-3 border-t border-line pt-4" role="search" aria-labelledby="dataset-search-title" data-testid="dataset-test-search">
      <h4 id="dataset-search-title" className="text-sm font-medium">{t[RSC.DATASETS_SEARCH_TITLE_TEXT]}</h4>
      <p className="text-xs text-muted">{t[RSC.DATASETS_SEARCH_HINT_MESSAGE]}</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid min-w-48 flex-1 gap-1 text-sm text-muted">
          {t[RSC.DATASETS_SEARCH_QUERY_LABEL]}
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                void run();
              }
            }}
          />
        </label>
        <label className="grid w-24 gap-1 text-sm text-muted">
          {t[SHARED.COMMON_TOPK_LABEL]}
          <Input type="number" min={1} max={20} value={topK} onChange={(event) => setTopK(event.target.value)} />
        </label>
        <Button type="button" disabled={query.trim() === "" || result.status === "running"} onClick={() => void run()}>{t[RSC.DATASETS_SEARCH_RUN_BUTTON]}</Button>
      </div>
      {result.status === "running" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_SEARCH_RUNNING_STATUS]}</p>}
      {result.status === "failed" && <p role="alert" className="text-sm text-danger">{t[RSC.DATASETS_SEARCH_FAILED_ALERT]}</p>}
      {result.status === "done" && (
        <>
          <p data-testid="dataset-search-meta" className="font-mono text-xs text-muted">
            {result.data.model} · {result.data.dimensions}
            {result.data.mrlDimensions !== null && `/${result.data.mrlDimensions}`} · {result.data.ms} ms
          </p>
          {result.data.hits.length === 0 ? (
            <p className="text-sm text-muted">{t[RSC.DATASETS_SEARCH_EMPTY_MESSAGE]}</p>
          ) : (
            <ol aria-label={t[RSC.DATASETS_SEARCH_HITS_LABEL]} data-testid="dataset-search-hits" className="grid gap-2">
              {result.data.hits.map((hit) => (
                <li key={hit.id} className="grid gap-1 rounded-md border border-line bg-canvas p-3 text-sm">
                  <span className="flex items-baseline justify-between gap-3">
                    <span className="min-w-0 truncate font-medium">{hit.title}</span>
                    <span className="shrink-0 font-mono text-xs" data-testid="dataset-search-score">
                      <span className="sr-only">{t[RSC.DATASETS_SEARCH_SCORE_LABEL]} </span>
                      {scoreText(hit.score) ?? t[RSC.DATASETS_SEARCH_IDENTIFIER_TEXT]}
                    </span>
                  </span>
                  <span className="font-mono text-xs text-muted">{hit.sourceId} #{hit.chunkIndex}</span>
                  <span className="whitespace-pre-wrap text-xs">{clip(hit.body, 500)}</span>
                </li>
              ))}
            </ol>
          )}
        </>
      )}
    </div>
  );
}
