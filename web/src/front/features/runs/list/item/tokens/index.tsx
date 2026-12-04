import type { ModelTally, RunTokenSummary, UsageKind } from "dualcontext_domain/common";
import { compactCount, embedded, flow } from "../../../../../components/token-usage/format";
import { modelLines } from "../../../../../components/token-usage/lines";
import { RSC } from "../../../../../components/token-usage/resource";
import { Tip } from "../../../../../components/token-usage/tip";
import type { Texts } from "../../../../../i18n";

/** 목록 한 줄의 토큰 수: 컨텍스트 · 채팅 · 임베딩. 마우스를 올리면 서버 · 모델별 상세. 항목 전체가 링크라 포커스 대상은 두지 않는다. */
export function RunItemTokens({ tokens, t }: { tokens: RunTokenSummary; t: Texts }) {
  const total = (kind: UsageKind, key: "input" | "output") => tokens.models.filter((model: ModelTally) => model.kind === kind).reduce((sum, model) => sum + model[key], 0);
  const has = (kind: UsageKind) => tokens.models.some((model) => model.kind === kind);
  const lines = [...(tokens.context !== null ? [`${t[RSC.TOKENS_CONTEXT_LABEL]} ${tokens.context.toLocaleString()} ${t[RSC.TOKENS_SIZE_LABEL]}`] : []), ...modelLines("chat", tokens.models, t), ...modelLines("embedding", tokens.models, t)];
  return (
    <Tip
      testId="run-item-tokens"
      focusable={false}
      lines={lines}
      data={{ "data-input": total("chat", "input"), "data-output": total("chat", "output"), "data-embedding": total("embedding", "input"), "data-context": tokens.context ?? "" }}
      className="flex shrink-0 gap-2 tabular-nums"
    >
      {tokens.context !== null && <span>{t[RSC.TOKENS_CONTEXT_LABEL]} {compactCount(tokens.context)}</span>}
      {has("chat") && <span>{flow(total("chat", "input"), total("chat", "output"))}</span>}
      {has("embedding") && <span>{embedded(total("embedding", "input"))}</span>}
    </Tip>
  );
}
