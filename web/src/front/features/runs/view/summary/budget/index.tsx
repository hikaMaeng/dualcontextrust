import { useState } from "react";
import { runNodeKey } from "dualcontext_domain/common";
import { FitList, sizeText } from "../../../../../components/budget";
import { RSC } from "../../../../../components/budget/resource";
import { formatCount } from "../../../../../components/token-usage/format";
import { RSC as TOKENS } from "../../../../../components/token-usage/resource";
import type { Texts } from "../../../../../i18n";
import type { RunDetail } from "../../../../../lib/run";
import { nodeText } from "../../workbench/canvas/labels";
import { type RunGraph, nodeOf } from "../../workbench/model";

/**
 * 실행의 컨텍스트 예산: 한 줄(창 · 크기 인자 · 맞춘 건수)이 보이고, 펼치면 창에서 나온 몫과 맞춘 기록, 크기 인자로 줄이기 전의 컨텍스트가 있다.
 * 예산 기록이 없는 실행(예산 기능 전)은 아무것도 그리지 않는다.
 */
export function RunBudget({ detail, graph, t }: { graph: RunGraph; detail: RunDetail; t: Texts }) {
  const [open, setOpen] = useState(false);
  const budget = detail.budget;
  if (!budget) return null;
  const { limits } = budget;
  const name = (key: string) => {
    if (key === runNodeKey.fit) return t[TOKENS.TOKENS_FITNODE_TEXT];
    const node = nodeOf(graph, key);
    return node ? nodeText(node, t, detail.query).title : key;
  };
  const rows: [string, string][] = limits
    ? [
        [t[RSC.BUDGET_WINDOW_LABEL], formatCount(limits.window)],
        // 입력 한도는 이 값을 남기기 전의 실행에는 없다.
        ...(limits.input ? [[t[RSC.BUDGET_INPUT_LABEL], formatCount(limits.input)] as [string, string]] : []),
        [t[RSC.BUDGET_ROOT_LABEL], formatCount(limits.root)],
        [t[RSC.BUDGET_NODE_LABEL], formatCount(limits.node)]
      ]
    : [];
  return (
    <section aria-label={t[RSC.BUDGET_HEADING]} data-testid="run-budget" data-size={budget.size ?? ""} data-fits={budget.fits.length} className="grid gap-1 text-sm">
      <p className="flex flex-wrap items-baseline gap-x-4">
        <span className="text-muted">{t[RSC.BUDGET_HEADING]}</span>
        {limits ? <span data-testid="run-budget-window" className="tabular-nums">{t[RSC.BUDGET_WINDOW_LABEL]} {formatCount(limits.window)}</span> : <span data-testid="run-budget-unused" className="text-muted">{t[RSC.BUDGET_UNUSED_MESSAGE]}</span>}
        <span data-testid="run-budget-size">{t[RSC.BUDGET_SIZE_LABEL]} {sizeText(budget.size, t)}</span>
        <span data-testid="run-budget-count" className="tabular-nums">{t[RSC.BUDGET_FITS_HEADING]} {budget.fits.length}</span>
      </p>
      {(budget.fits.length > 0 || limits) && (
        <details data-testid="run-budget-detail" onToggle={e => setOpen(e.currentTarget.open)}>
          <summary className="cursor-pointer text-muted">{t[RSC.BUDGET_FITS_HEADING]}</summary>
          {open && <div className="grid gap-2 ps-4 pt-1">
            {rows.length > 0 && (
              <dl className="grid grid-cols-[max-content_1fr] gap-x-3 gap-y-0.5 tabular-nums">
                {rows.map(([label, value]) => (
                  <div key={label} className="contents"><dt className="text-muted">{label}</dt><dd>{value}</dd></div>
                ))}
              </dl>
            )}
            {budget.fits.length === 0 ? <p className="text-muted">{t[RSC.BUDGET_FITS_EMPTY_MESSAGE]}</p> : <FitList fits={budget.fits} name={name} testId="run-budget-fits" t={t} />}
            {budget.droppedFits > 0 && <p className="text-muted">{t[RSC.BUDGET_FITS_DROPPED_LABEL]}: {budget.droppedFits}</p>}
            {budget.original !== undefined && (
              <details data-testid="run-budget-original">
                <summary className="cursor-pointer text-muted">{t[RSC.BUDGET_ORIGINAL_LABEL]}</summary>
                <pre className="mt-1 max-h-96 overflow-auto whitespace-pre-wrap rounded-md border border-line bg-sidebar p-3 font-mono text-xs">{budget.original}</pre>
              </details>
            )}
          </div>}
        </details>
      )}
    </section>
  );
}
