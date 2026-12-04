import { useEffect, useState } from "react";
import type { DatasetEmbedding, DatasetSourceKind } from "dualcontext_domain/common";
import { Field } from "../../../components/layout";
import { Button } from "../../../components/ui/button";
import { Input, Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { datasetsApi } from "../client";
import { DatasetCard } from "../frame";
import { mrlChoices, mrlRequired, positiveIntOrNull, withModel } from "./model";
import { RSC } from "./resource";

type Props = {
  embedding: DatasetEmbedding;
  kind: DatasetSourceKind;
  onChange: (embedding: DatasetEmbedding) => void;
  t: Texts;
};

type Probe = { status: "idle" | "probing" | "failed" } | { status: "done"; dimensions: number; ms: number };

/**
 * 카드 4 임베딩: 모델(AI 서버 설정의 임베딩 서버가 주는 목록 + 직접 입력) · 원본 차원(시험 임베딩으로 측정) · MRL 차원.
 * 「고급」에 문서 · 질의 접두 문구와 입력 한도. 기존 테이블은 차원이 DB 값이라 측정은 모델이 맞는지 확인만 한다.
 */
export function EmbeddingCard({ embedding, kind, onChange, t }: Props) {
  const [models, setModels] = useState<{ status: "loading" | "ready" | "failed"; items: string[] }>({ status: "loading", items: [] });
  const [probe, setProbe] = useState<Probe>({ status: "idle" });
  const fixed = kind === "table";

  useEffect(() => {
    let live = true;
    datasetsApi
      .embeddingModels()
      .then((response) => live && setModels({ status: "ready", items: response.models }))
      .catch(() => live && setModels({ status: "failed", items: [] }));
    return () => {
      live = false;
    };
  }, []);

  const measure = async () => {
    setProbe({ status: "probing" });
    try {
      const result = await datasetsApi.probe({ model: embedding.model, documentPrefix: embedding.documentPrefix });
      setProbe({ status: "done", dimensions: result.dimensions, ms: result.ms });
      if (!fixed) {
        const keep = embedding.mrlDimensions !== null && embedding.mrlDimensions < result.dimensions;
        onChange({ ...embedding, dimensions: result.dimensions, mrlDimensions: keep ? embedding.mrlDimensions : null });
      }
    } catch {
      setProbe({ status: "failed" });
    }
  };

  const choices = mrlChoices(embedding.dimensions, embedding.mrlDimensions);
  return (
    <DatasetCard id="dataset-embedding" step={4} testId="dataset-card-embedding" title={t[RSC.DATASETS_EMBEDDING_TITLE_TEXT]} description={t[RSC.DATASETS_EMBEDDING_DESCRIPTION_MESSAGE]}>
      <div className="grid gap-3 md:grid-cols-[2fr_1fr_1fr]">
        <div className="grid content-start gap-1">
          <Field label={t[RSC.DATASETS_EMBEDDING_MODEL_LABEL]}>
            <Input
              list="dataset-embedding-models"
              data-testid="dataset-embedding-model"
              className="font-mono"
              aria-describedby="dataset-embedding-model-hint"
              value={embedding.model}
              onChange={(event) => {
                setProbe({ status: "idle" });
                onChange(fixed ? { ...embedding, model: event.target.value } : withModel(embedding, event.target.value));
              }}
            />
          </Field>
          <datalist id="dataset-embedding-models">
            {models.items.map((model) => <option key={model} value={model} />)}
          </datalist>
          <p id="dataset-embedding-model-hint" className="text-xs text-muted">{t[RSC.DATASETS_EMBEDDING_MODEL_HINT_MESSAGE]}</p>
          {models.status === "failed" && <p role="alert" className="text-xs text-danger">{t[RSC.DATASETS_EMBEDDING_MODELS_FAILED_ALERT]}</p>}
        </div>
        <div className="grid content-start gap-1 text-sm">
          <span className="text-muted">{t[RSC.DATASETS_EMBEDDING_DIMENSIONS_LABEL]}</span>
          <output data-testid="dataset-embedding-dimensions" className="flex h-10 items-center font-mono">
            {embedding.dimensions ?? t[RSC.DATASETS_EMBEDDING_DIMENSIONS_UNKNOWN_TEXT]}
          </output>
          <Button type="button" variant="outline" size="sm" disabled={embedding.model.trim() === "" || probe.status === "probing"} onClick={() => void measure()}>
            {t[RSC.DATASETS_EMBEDDING_PROBE_BUTTON]}
          </Button>
          {probe.status === "probing" && <p role="status" className="text-xs text-muted">{t[RSC.DATASETS_EMBEDDING_PROBING_STATUS]}</p>}
          {probe.status === "failed" && <p role="alert" className="text-xs text-danger">{t[RSC.DATASETS_EMBEDDING_PROBE_FAILED_ALERT]}</p>}
          {probe.status === "done" && (
            <p role="status" className="text-xs text-muted">
              {probe.dimensions} · {probe.ms} {t[RSC.DATASETS_EMBEDDING_PROBE_MS_TEXT]}
            </p>
          )}
          {probe.status === "done" && fixed && embedding.dimensions !== null && probe.dimensions !== embedding.dimensions && (
            <p role="alert" className="text-xs text-danger">{t[RSC.DATASETS_EMBEDDING_PROBE_MISMATCH_ALERT]}</p>
          )}
        </div>
        <div className="grid content-start gap-1">
          <Field label={t[RSC.DATASETS_EMBEDDING_MRL_LABEL]}>
            <Select
              data-testid="dataset-embedding-mrl"
              disabled={fixed || embedding.dimensions === null}
              value={embedding.mrlDimensions === null ? "" : String(embedding.mrlDimensions)}
              onChange={(event) => onChange({ ...embedding, mrlDimensions: positiveIntOrNull(event.target.value) })}
            >
              <option value="">{t[RSC.DATASETS_EMBEDDING_MRL_NONE_TEXT]}</option>
              {choices.map((value) => <option key={value} value={String(value)}>{value}</option>)}
            </Select>
          </Field>
          <p className="text-xs text-muted">{t[RSC.DATASETS_EMBEDDING_MRL_HINT_MESSAGE]}</p>
          {mrlRequired(embedding.dimensions) && embedding.mrlDimensions === null && <p role="alert" className="text-xs text-danger">{t[RSC.DATASETS_EMBEDDING_MRL_REQUIRED_ALERT]}</p>}
        </div>
      </div>
      <details className="rounded-md border border-line px-3 py-2">
        <summary className="cursor-pointer text-sm text-muted">{t[RSC.DATASETS_EMBEDDING_ADVANCED_TEXT]}</summary>
        <div className="mt-3 grid gap-3 sm:grid-cols-2">
          <Field label={t[RSC.DATASETS_EMBEDDING_DOCUMENT_PREFIX_LABEL]}>
            <Input className="font-mono" value={embedding.documentPrefix} onChange={(event) => onChange({ ...embedding, documentPrefix: event.target.value })} />
          </Field>
          <Field label={t[RSC.DATASETS_EMBEDDING_QUERY_PREFIX_LABEL]}>
            <Input className="font-mono" value={embedding.queryPrefix} onChange={(event) => onChange({ ...embedding, queryPrefix: event.target.value })} />
          </Field>
          <p className="text-xs text-muted sm:col-span-2">{t[RSC.DATASETS_EMBEDDING_PREFIX_HINT_MESSAGE]}</p>
          <Field label={t[RSC.DATASETS_EMBEDDING_INPUT_LIMIT_LABEL]}>
            <Input type="number" min={1} value={embedding.inputLimit ?? ""} onChange={(event) => onChange({ ...embedding, inputLimit: positiveIntOrNull(event.target.value) })} />
          </Field>
          <p className="self-end text-xs text-muted">{t[RSC.DATASETS_EMBEDDING_INPUT_LIMIT_HINT_MESSAGE]}</p>
        </div>
      </details>
    </DatasetCard>
  );
}
