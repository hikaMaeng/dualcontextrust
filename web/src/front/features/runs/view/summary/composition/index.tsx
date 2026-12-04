import { useState } from "react";
import { compositionOf } from "dualcontext_domain/common";
import { TokenComposition } from "../../../../../components/token-composition";
import { RSC } from "../../../../../components/token-composition/resource";
import type { Texts } from "../../../../../i18n";
import type { RunDetail } from "../../../../../lib/run";
import { graphNodeKey } from "../../workbench/model/usage";

/** 실행 하나의 토큰 구성(펼치면 계산해 보인다). 노드는 그래프의 노드 단위로 묶고, 이름은 노드별 소비 구조와 같다. */
export function RunTokenComposition({ detail, nodeName, t }: { detail: RunDetail; nodeName: (id: string) => string; t: Texts }) {
  const [open, setOpen] = useState(false);
  const usage = detail.usage;
  if (!usage) return null;
  return (
    <details data-testid="run-composition" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="cursor-pointer text-muted">{t[RSC.COMPOSITION_HEADING]}</summary>
      {open && (
        <div className="ps-4 pt-1">
          <TokenComposition composition={compositionOf([{ usage, budget: detail.budget }], graphNodeKey)} nodeName={nodeName} t={t} />
        </div>
      )}
    </details>
  );
}
