import { useState } from "react";
import { groupUsage, runNodeKey } from "dualcontext_domain/common";
import { TokenBadges } from "../../../../../components/token-usage/badge";
import { RSC } from "../../../../../components/token-usage/resource";
import type { Texts } from "../../../../../i18n";
import type { RunDetail } from "../../../../../lib/run";
import { RunTokenComposition } from "../composition";
import { nodeText } from "../../workbench/canvas/labels";
import { type RunGraph, nodeOf } from "../../workbench/model";
import { graphNodeKey, usageOf } from "../../workbench/model/usage";

/**
 * 실행의 토큰: 최종 컨텍스트 · 채팅 · 임베딩의 수만 한 줄로 보이고, 노드별 소비 구조는 펼치면 같은 모양의 줄로 늘어선다.
 * 서버 · 모델 · 단계 · 요청 같은 상세는 값에 마우스를 올리면 뜬다. 장부가 없는 실행(계측 전)은 안내 한 줄이다.
 */
export function RunTokens({ detail, graph, t }: { graph: RunGraph; detail: RunDetail; t: Texts }) {
  const [open, setOpen] = useState(false);
  const usage = detail.usage;
  if (!usage) return <p data-testid="run-tokens-empty" className="text-sm text-muted">{t[RSC.TOKENS_EMPTY_MESSAGE]}</p>;
  const nodeName = (id: string) => {
    if (id === runNodeKey.fit) return t[RSC.TOKENS_FITNODE_TEXT];
    const node = nodeOf(graph, id);
    if (!node) return id;
    const text = nodeText(node, t, detail.query);
    return node.kind === "answer" || node.kind === "evaluate" ? `${text.title} · ${text.sub}` : text.title;
  };
  return (
    <section aria-label={t[RSC.TOKENS_HEADING]} data-testid="run-tokens" className="grid gap-1 text-sm">
      <p className="flex flex-wrap items-baseline gap-x-4">
        <span className="text-muted">{t[RSC.TOKENS_HEADING]}</span>
        <TokenBadges entries={usage.entries} requests={usage.requests} {...(usage.context ? { context: { usage, size: usage.context, materials: usage.materials } } : {})} final testId="run-tokens-totals" t={t} />
      </p>
      <RunTokenComposition detail={detail} nodeName={nodeName} t={t} />
      <details onToggle={e => setOpen(e.currentTarget.open)} data-testid="run-tokens-node-section">
        <summary className="cursor-pointer text-muted">{t[RSC.TOKENS_BYNODE_HEADING]}</summary>
        {open && <ul data-testid="run-tokens-nodes" className="grid gap-1 ps-4 pt-1">
          {groupUsage(usage.entries, (entry) => graphNodeKey(entry.node)).map((group) => (
            <li key={group.key} data-testid="run-tokens-node" data-node={group.key} className="flex flex-wrap items-baseline justify-between gap-x-4">
              <span className="min-w-0 flex-1 break-words">{nodeName(group.key)}</span>
              <TokenBadges {...usageOf(usage, group.key)} testId="run-tokens-node-badges" t={t} />
            </li>
          ))}
        </ul>}
      </details>
    </section>
  );
}
