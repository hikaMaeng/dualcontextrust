import { datasetSemanticDefaults, datasetSemanticLimits, type DatasetSemanticChunking, type DatasetSemanticPreview } from "dualcontext_domain/common";
import { Field } from "../../../../components/layout";
import { Input } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { intField } from "../model";
import { RSC } from "./resource";

type Props = {
  /** 저장된 설정(없으면 출발값으로 보인다). */
  semantic: DatasetSemanticChunking | undefined;
  /** 마지막 미리보기의 의미 청킹 계측(없으면 null). */
  preview: DatasetSemanticPreview | null;
  onChange: (semantic: DatasetSemanticChunking) => void;
  t: Texts;
};

const numberValue = (value: number) => (Number.isNaN(value) ? "" : String(value));
const count = (value: number | null) => (value === null ? "-" : value.toLocaleString());

/**
 * 의미 청킹(semantic) 설정: 분위수 · 문장 창, 비용 안내(문장 수만큼 임베딩 호출 추가), 미리보기의 임베딩 계측과 출처 전체 예상.
 * 미리보기는 표본 일부만 임베딩한다(서버 preview 의 표본 상한).
 */
export function SemanticOptions({ semantic, preview, onChange, t }: Props) {
  const value = semantic ?? datasetSemanticDefaults;
  const { percentile, window } = datasetSemanticLimits;
  return (
    <div className="grid gap-3 rounded-md border border-line px-3 py-2" data-testid="dataset-chunking-semantic">
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t[RSC.DATASETS_SEMANTIC_PERCENTILE_LABEL]}>
          <Input
            type="number"
            min={percentile.min}
            max={percentile.max}
            data-testid="dataset-chunking-semantic-percentile"
            value={numberValue(value.breakpointPercentile)}
            onChange={(event) => onChange({ ...value, breakpointPercentile: intField(event.target.value) })}
          />
        </Field>
        <Field label={t[RSC.DATASETS_SEMANTIC_WINDOW_LABEL]}>
          <Input
            type="number"
            min={window.min}
            max={window.max}
            data-testid="dataset-chunking-semantic-window"
            value={numberValue(value.windowSentences)}
            onChange={(event) => onChange({ ...value, windowSentences: intField(event.target.value) })}
          />
        </Field>
      </div>
      <p role="note" data-testid="dataset-chunking-semantic-cost" className="text-sm text-muted">{t[RSC.DATASETS_SEMANTIC_COST_MESSAGE]}</p>
      {preview !== null && (
        <dl aria-label={t[RSC.DATASETS_SEMANTIC_STATS_LABEL]} data-testid="dataset-chunking-semantic-stats" className="grid grid-cols-2 gap-x-6 gap-y-1 text-sm sm:grid-cols-[auto_1fr_auto_1fr]">
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_SAMPLED_LABEL]}</dt>
          <dd>{preview.sampledDocuments.toLocaleString()}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_PREVIEW_CALLS_LABEL]}</dt>
          <dd className="font-mono">{preview.embedInputs.toLocaleString()} / {preview.embedCalls.toLocaleString()}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_CACHED_LABEL]}</dt>
          <dd>{preview.cachedInputs.toLocaleString()}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_FALLBACK_LABEL]}</dt>
          <dd>{preview.fallbackDocuments.toLocaleString()}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_ESTIMATED_INPUTS_LABEL]}</dt>
          <dd data-testid="dataset-semantic-estimated-inputs">{count(preview.estimatedInputs)}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_SEMANTIC_ESTIMATED_CALLS_LABEL]}</dt>
          <dd data-testid="dataset-semantic-estimated-calls">{count(preview.estimatedCalls)}</dd>
        </dl>
      )}
    </div>
  );
}
