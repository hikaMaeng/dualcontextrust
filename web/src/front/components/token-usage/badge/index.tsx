import { splitUsage, type RunUsage, type TextSize, type UsageEntry, type UsageRequest } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { compactCount, embedded, flow } from "../format";
import { contextLines, kindLabel, usageLines } from "../lines";
import { RSC } from "../resource";
import { Tip } from "../tip";

type Props = {
  entries: UsageEntry[];
  /** 상세에 하나씩 늘어놓을 요청(없으면 합계만). */
  requests?: UsageRequest[];
  context?: { usage: RunUsage; size: TextSize; materials: RunUsage["materials"] };
  /** context 가 실행의 최종 컨텍스트인가(아니면 노드가 만든 컨텍스트). */
  final?: boolean;
  testId: string;
  t: Texts;
};

/** 화면에 보이는 토큰: 컨텍스트 · 채팅(↑입력 ↓출력) · 임베딩(◇입력)의 수만. 각 값에 마우스를 올리면 그 상세가 뜬다. */
export function TokenBadges({ entries, requests = [], context, final = false, testId, t }: Props) {
  const { chat, embedding } = splitUsage(entries);
  return (
    <span data-testid={testId} className="inline-flex flex-wrap items-baseline gap-x-4 gap-y-1">
      {context && (
        <Tip testId="token-context" data={{ "data-tokens": context.size.tokens }} lines={contextLines(context.usage, context.size, context.materials, t)}>
          <span className="text-muted">{t[final ? RSC.TOKENS_CONTEXT_LABEL : RSC.TOKENS_NODECONTEXT_LABEL]}</span> <strong>{compactCount(context.size.tokens)}</strong>
        </Tip>
      )}
      {chat.calls > 0 && (
        <Tip testId="token-chat" data={{ "data-input": chat.input, "data-output": chat.output }} lines={usageLines("chat", entries, t, requests)}>
          <span className="text-muted">{kindLabel("chat", t)}</span> {flow(chat.input, chat.output)}
        </Tip>
      )}
      {embedding.calls > 0 && (
        <Tip testId="token-embedding" data={{ "data-input": embedding.input }} lines={usageLines("embedding", entries, t, requests)}>
          <span className="text-muted">{kindLabel("embedding", t)}</span> {embedded(embedding.input)}
        </Tip>
      )}
    </span>
  );
}
