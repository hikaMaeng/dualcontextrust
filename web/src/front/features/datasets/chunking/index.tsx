import { datasetSemanticDefaults, type DatasetChunking, type DatasetSourceKind } from "dualcontext_domain/common";
import { Field } from "../../../components/layout";
import { Checkbox, Input, Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { DatasetCard } from "../frame";
import { usesChunking, type PreviewState } from "../model";
import { PreviewWarnings } from "../warnings";
import { TokenDistribution } from "./distribution";
import { intField } from "./model";
import { RSC } from "./resource";
import { SemanticOptions } from "./semantic";

type Props = {
  chunking: DatasetChunking;
  kind: DatasetSourceKind;
  /** 모델 토크나이저를 고를 때 처음 채울 이름(임베딩 모델). */
  embeddingModel: string;
  preview: PreviewState;
  onChange: (chunking: DatasetChunking) => void;
  t: Texts;
};

const methods: { id: DatasetChunking["method"]; key: RSC }[] = [
  { id: "recursive", key: RSC.DATASETS_CHUNKING_METHOD_RECURSIVE_TEXT },
  { id: "markdown", key: RSC.DATASETS_CHUNKING_METHOD_MARKDOWN_TEXT },
  { id: "semantic", key: RSC.DATASETS_CHUNKING_METHOD_SEMANTIC_TEXT },
  { id: "token", key: RSC.DATASETS_CHUNKING_METHOD_TOKEN_TEXT },
  { id: "none", key: RSC.DATASETS_CHUNKING_METHOD_NONE_TEXT }
];

const numberValue = (value: number) => (Number.isNaN(value) ? "" : String(value));
const clip = (text: string, size: number) => (text.length > size ? `${text.slice(0, size)}…` : text);

/**
 * 카드 3 청킹: 방식 · 최대 토큰 · 겹침, 「고급」 접기(최소 토큰 · 제목 접두 · front matter · 토크나이저).
 * 방식 안내: recursive · markdown 은 문장 단위 보장(모델 호출 없음), token 은 문장이 잘릴 수 있음, semantic 은 분위수 · 창과 임베딩 비용 안내(semantic/).
 * 아래는 공유 미리보기의 청킹 표본: 개수 · 예상 청크 · 토큰 통계 · 분포 · 실제 청크. 토크나이저가 임베딩 모델과 다르면 근사치로 표시한다.
 */
export function ChunkingCard({ chunking, kind, embeddingModel, preview, onChange, t }: Props) {
  const set = <K extends keyof DatasetChunking>(key: K, value: DatasetChunking[K]) => onChange({ ...chunking, [key]: value });
  // semantic 을 처음 고르면 출발값을 채운다(저장 값에 semantic 이 없던 옛 설정 포함).
  const setMethod = (method: DatasetChunking["method"]) =>
    onChange(method === "semantic" && chunking.semantic === undefined ? { ...chunking, method, semantic: { ...datasetSemanticDefaults } } : { ...chunking, method });
  const data = preview.status === "idle" ? null : preview.data;
  return (
    <DatasetCard id="dataset-chunking" step={3} testId="dataset-card-chunking" title={t[RSC.DATASETS_CHUNKING_TITLE_TEXT]} description={t[RSC.DATASETS_CHUNKING_DESCRIPTION_MESSAGE]}>
      {!usesChunking(kind) ? (
        <p className="text-sm text-muted">{t[RSC.DATASETS_CHUNKING_TABLE_MESSAGE]}</p>
      ) : (
        <>
          <div className="grid gap-3 sm:grid-cols-3">
            <Field label={t[RSC.DATASETS_CHUNKING_METHOD_LABEL]}>
              <Select data-testid="dataset-chunking-method" value={chunking.method} onChange={(event) => setMethod(event.target.value as DatasetChunking["method"])}>
                {methods.map((method) => <option key={method.id} value={method.id}>{t[method.key]}</option>)}
              </Select>
            </Field>
            <Field label={t[RSC.DATASETS_CHUNKING_MAXTOKENS_LABEL]}>
              <Input type="number" min={1} data-testid="dataset-chunking-max" value={numberValue(chunking.maxTokens)} onChange={(event) => set("maxTokens", intField(event.target.value))} />
            </Field>
            <Field label={t[RSC.DATASETS_CHUNKING_OVERLAP_LABEL]}>
              <Input
                type="number"
                min={0}
                disabled={chunking.method === "none"}
                value={numberValue(chunking.overlapTokens)}
                onChange={(event) => set("overlapTokens", intField(event.target.value))}
              />
            </Field>
          </div>
          {chunking.method === "token" && (
            <p role="note" data-testid="dataset-chunking-token-note" className="text-sm text-danger">{t[RSC.DATASETS_CHUNKING_TOKEN_NOTE_MESSAGE]}</p>
          )}
          {(chunking.method === "recursive" || chunking.method === "markdown") && (
            <p role="note" data-testid="dataset-chunking-sentence-note" className="text-sm text-muted">{t[RSC.DATASETS_CHUNKING_SENTENCE_NOTE_MESSAGE]}</p>
          )}
          {chunking.method === "semantic" && (
            <SemanticOptions semantic={chunking.semantic} preview={data?.semantic ?? null} onChange={(semantic) => set("semantic", semantic)} t={t} />
          )}
          <details className="rounded-md border border-line px-3 py-2">
            <summary className="cursor-pointer text-sm text-muted">{t[RSC.DATASETS_CHUNKING_ADVANCED_TEXT]}</summary>
            <div className="mt-3 grid gap-3 sm:grid-cols-2">
              <Field label={t[RSC.DATASETS_CHUNKING_TOKENIZER_LABEL]}>
                <Select
                  value={chunking.tokenizer.kind}
                  onChange={(event) => set("tokenizer", event.target.value === "huggingface" ? { kind: "huggingface", model: embeddingModel } : { kind: "builtin" })}
                >
                  <option value="builtin">{t[RSC.DATASETS_CHUNKING_TOKENIZER_BUILTIN_TEXT]}</option>
                  <option value="huggingface">{t[RSC.DATASETS_CHUNKING_TOKENIZER_HUGGINGFACE_TEXT]}</option>
                </Select>
              </Field>
              {chunking.tokenizer.kind === "huggingface" && (
                <Field label={t[RSC.DATASETS_CHUNKING_TOKENIZER_MODEL_LABEL]}>
                  <Input className="font-mono" value={chunking.tokenizer.model} onChange={(event) => set("tokenizer", { kind: "huggingface", model: event.target.value })} />
                </Field>
              )}
              <Field label={t[RSC.DATASETS_CHUNKING_MINTOKENS_LABEL]}>
                <Input type="number" min={0} value={numberValue(chunking.minTokens)} onChange={(event) => set("minTokens", intField(event.target.value))} />
              </Field>
              <div className="grid content-end gap-2">
                <label className="flex items-center gap-2 text-sm">
                  <Checkbox checked={chunking.headingPrefix} onChange={(event) => set("headingPrefix", event.target.checked)} />
                  {t[RSC.DATASETS_CHUNKING_HEADING_LABEL]}
                </label>
                <label className="flex items-center gap-2 text-sm">
                  <Checkbox checked={chunking.stripFrontMatter} onChange={(event) => set("stripFrontMatter", event.target.checked)} />
                  {t[RSC.DATASETS_CHUNKING_FRONTMATTER_LABEL]}
                </label>
              </div>
            </div>
          </details>
          {preview.status === "idle" && <p className="text-sm text-muted">{t[RSC.DATASETS_CHUNKING_WAITING_MESSAGE]}</p>}
          {preview.status === "loading" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_CHUNKING_LOADING_STATUS]}</p>}
          {data !== null && (
            <div className="grid gap-3" data-testid="dataset-chunking-result">
              {data.tokenizer !== null && (
                <p className="flex flex-wrap items-center gap-2 text-sm">
                  <span className="text-muted">{t[RSC.DATASETS_CHUNKING_TOKENIZER_USED_LABEL]}</span>
                  <span className="font-mono">{data.tokenizer.name}</span>
                  {data.tokenizer.approximate && (
                    <span data-testid="dataset-tokenizer-approximate" className="rounded border border-danger px-1.5 text-xs text-danger">{t[RSC.DATASETS_CHUNKING_APPROXIMATE_TEXT]}</span>
                  )}
                </p>
              )}
              {data.stats !== null && (
                <dl aria-label={t[RSC.DATASETS_CHUNKING_STATS_LABEL]} className="grid grid-cols-2 gap-x-6 gap-y-1 text-sm sm:grid-cols-[auto_1fr_auto_1fr]">
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_SAMPLE_DOCUMENTS_LABEL]}</dt>
                  <dd>{data.stats.documents.toLocaleString()}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_SAMPLE_CHUNKS_LABEL]}</dt>
                  <dd>{data.stats.chunks.toLocaleString()}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_ESTIMATED_LABEL]}</dt>
                  <dd data-testid="dataset-estimated-chunks">{data.estimatedChunks?.toLocaleString() ?? "-"}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_OVERSIZED_LABEL]}</dt>
                  <dd className={data.stats.oversized > 0 ? "text-danger" : undefined}>{data.stats.oversized.toLocaleString()}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_MID_SENTENCE_LABEL]}</dt>
                  <dd data-testid="dataset-mid-sentence-cuts" className={data.stats.midSentenceCuts > 0 ? "text-danger" : undefined}>{data.stats.midSentenceCuts.toLocaleString()}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_SPLIT_SENTENCES_LABEL]}</dt>
                  <dd data-testid="dataset-split-sentences">{data.stats.splitSentences.toLocaleString()}</dd>
                  <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_NO_OVERLAP_LABEL]}</dt>
                  <dd data-testid="dataset-no-overlap-chunks">{data.stats.noOverlapChunks.toLocaleString()}</dd>
                  {data.stats.tokens !== null && (
                    <>
                      <dt className="text-muted">{t[RSC.DATASETS_CHUNKING_TOKENS_LABEL]}</dt>
                      <dd className="font-mono sm:col-span-3">
                        {data.stats.tokens.min} / {Math.round(data.stats.tokens.mean)} / {data.stats.tokens.p50} / {data.stats.tokens.p95} / {data.stats.tokens.max}
                      </dd>
                    </>
                  )}
                </dl>
              )}
              <PreviewWarnings warnings={data.warnings} only={["approximate-tokenizer", "oversized-chunks", "split-sentences", "semantic-failed", "input-limit-exceeded"]} t={t} />
              <TokenDistribution tokens={data.chunks.map((chunk) => chunk.tokens)} maxTokens={chunking.maxTokens} t={t} />
              {data.chunks.length > 0 && (
                <ol aria-label={t[RSC.DATASETS_CHUNKING_CHUNKS_LABEL]} data-testid="dataset-chunk-samples" className="grid max-h-96 gap-2 overflow-y-auto">
                  {data.chunks.slice(0, 8).map((chunk) => (
                    <li key={`${chunk.docId}-${chunk.index}`} className="grid gap-1 rounded-md border border-line bg-canvas p-3">
                      <span className="flex justify-between gap-2 text-xs text-muted">
                        <span className="min-w-0 truncate font-mono">{chunk.docId} #{chunk.index}</span>
                        <span className={chunk.tokens > chunking.maxTokens ? "shrink-0 text-danger" : "shrink-0"}>
                          {chunk.tokens} {t[RSC.DATASETS_CHUNKING_CHUNK_TOKENS_TEXT]}
                        </span>
                      </span>
                      <span className="whitespace-pre-wrap text-xs">{clip(chunk.text, 600)}</span>
                    </li>
                  ))}
                </ol>
              )}
            </div>
          )}
        </>
      )}
    </DatasetCard>
  );
}
