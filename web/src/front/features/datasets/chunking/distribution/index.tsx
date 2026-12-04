import type { Texts } from "../../../../i18n";
import { cn } from "../../../../lib/utils";
import { binRatio, tokenHistogram } from "../model";
import { RSC } from "./resource";

/** 표본 청크의 토큰 분포 막대그래프. 막대마다 구간과 개수를 화면 읽기용 글로 갖는다. 한도 초과 구간은 위험 색. */
export function TokenDistribution({ tokens, maxTokens, t }: { tokens: number[]; maxTokens: number; t: Texts }) {
  const bins = tokenHistogram(tokens, maxTokens);
  if (bins.length === 0) return null;
  return (
    <figure className="grid gap-2" aria-labelledby="dataset-distribution-title" data-testid="dataset-token-distribution">
      <figcaption id="dataset-distribution-title" className="text-sm font-medium">{t[RSC.DATASETS_DISTRIBUTION_TITLE_TEXT]}</figcaption>
      <ol aria-label={t[RSC.DATASETS_DISTRIBUTION_BINS_LABEL]} className="flex h-24 items-end gap-1 border-b border-line">
        {bins.map((bin) => (
          <li key={bin.from} className="flex h-full flex-1 flex-col justify-end" data-over={bin.over || undefined}>
            <span className="sr-only">
              {bin.from}–{bin.to}: {bin.count}
              {bin.over && ` ${t[RSC.DATASETS_DISTRIBUTION_OVER_TEXT]}`}
            </span>
            <span aria-hidden="true" className={cn("block rounded-t", bin.over ? "bg-danger" : "bg-accent")} style={{ height: `${Math.max(bin.count > 0 ? 4 : 0, binRatio(bin, bins) * 100)}%` }} />
          </li>
        ))}
      </ol>
      <div aria-hidden="true" className="flex justify-between font-mono text-xs text-muted">
        <span>0</span>
        <span>{bins[bins.length - 1].to}</span>
      </div>
    </figure>
  );
}
