import { groupUsage, sumTally, type CallTokens, type LlmCall, type ModelTally, type RunUsage, type UsageEntry, type UsageKind, type UsageRequest } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { formatCount } from "../format";
import { RSC } from "../resource";
import { stageLabel } from "../stage";

/** 마우스오버 상세의 글. 한 줄이 한 항목이고, 같은 글을 HTML 말풍선과 SVG title 이 함께 쓴다. */

const sourceKey = { server: RSC.TOKENS_SOURCE_SERVER_TEXT, estimate: RSC.TOKENS_SOURCE_ESTIMATE_TEXT, mixed: RSC.TOKENS_SOURCE_MIXED_TEXT, none: RSC.TOKENS_SOURCE_NONE_TEXT } as const;
export const sourceLabel = (source: CallTokens["source"] | "none", t: Texts): string => t[sourceKey[source]];
export const kindLabel = (kind: UsageKind, t: Texts): string => t[kind === "chat" ? RSC.TOKENS_CHAT_LABEL : RSC.TOKENS_EMBEDDING_LABEL];

const part = (label: string, value: number) => `${label} ${formatCount(value)}`;
const amounts = (kind: UsageKind, input: number, output: number, t: Texts) =>
  kind === "chat" ? `${part(t[RSC.TOKENS_INPUT_LABEL], input)} · ${part(t[RSC.TOKENS_OUTPUT_LABEL], output)}` : part(t[RSC.TOKENS_INPUT_LABEL], input);

/** 상세에 늘어놓는 요청의 수. 넘으면 남은 수만 적는다. */
export const maxListed = 8;

/**
 * 한 종류(채팅 또는 임베딩)의 상세: 합계 → 서버 · 모델별 → 단계(조사원)별 → 요청 하나씩(requests 를 준 경우).
 * 해당 종류의 항목이 없으면 빈 목록.
 */
export function usageLines(kind: UsageKind, entries: UsageEntry[], t: Texts, requests: UsageRequest[] = []): string[] {
  const own = entries.filter((entry) => entry.kind === kind);
  if (own.length === 0) return [];
  const total = sumTally(own);
  const lines = [
    `${kindLabel(kind, t)} · ${amounts(kind, total.input, total.output, t)}${kind === "chat" ? ` (${part(t[RSC.TOKENS_REASONING_LABEL], total.reasoning)})` : ""}`,
    `${part(t[RSC.TOKENS_CALLS_LABEL], total.calls)}${total.failed > 0 ? ` · ${part(t[RSC.TOKENS_FAILED_LABEL], total.failed)}` : ""} · ${t[RSC.TOKENS_MEASURED_LABEL]} ${formatCount(total.measured)}/${formatCount(total.calls)}`,
    `[${t[RSC.TOKENS_MODEL_LABEL]}]`
  ];
  for (const group of groupUsage(own, (entry) => JSON.stringify([entry.server, entry.model]))) {
    const [server, model] = JSON.parse(group.key) as [string | null, string];
    lines.push(`${model} @ ${server ?? "?"}`, `  ${amounts(kind, group.input, group.output, t)} · ${part(t[RSC.TOKENS_CALLS_LABEL], group.calls)}`);
  }
  lines.push(`[${t[RSC.TOKENS_BYSTAGE_HEADING]}]`);
  for (const group of groupUsage(own, (entry) => JSON.stringify([entry.stage, entry.researcher ?? ""]))) {
    const [stage, researcher] = JSON.parse(group.key) as [string, string];
    lines.push(`${[stageLabel(stage, t), researcher].filter((name) => name !== "").join(" · ")}: ${amounts(kind, group.input, group.output, t)}`);
  }
  const sent = requests.filter((request) => request.kind === kind);
  if (sent.length > 0) {
    lines.push(`[${t[RSC.TOKENS_REQUESTS_HEADING]}]`);
    for (const request of sent.slice(0, maxListed)) lines.push(`#${request.seq} ${stageLabel(request.stage, t)} · ${request.model} · ${amounts(kind, request.input, request.output, t)} · ${sourceLabel(request.source, t)}`);
    if (sent.length > maxListed) lines.push(`… +${formatCount(sent.length - maxListed)}`);
  }
  if (total.measured < total.calls) lines.push(t[kind === "chat" ? RSC.TOKENS_ESTIMATE_MESSAGE : RSC.TOKENS_EMBEDDINGESTIMATE_MESSAGE]);
  return lines;
}

/** 모델 호출 한 건의 상세: 보낸 서버 · 모델, 토큰, 출처, 토크나이저로 센 값. */
export function callLines(call: LlmCall, t: Texts): string[] {
  const { tokens } = call;
  const lines = [`${t[RSC.TOKENS_SERVER_LABEL]} ${call.server ?? "?"}`, `${t[RSC.TOKENS_MODEL_LABEL]} ${call.model ?? "?"}`];
  if (!tokens) return lines;
  lines.push(
    `${amounts("chat", tokens.input, tokens.output, t)} (${part(t[RSC.TOKENS_REASONING_LABEL], tokens.reasoning)})`,
    `${t[RSC.TOKENS_SOURCE_LABEL]} ${sourceLabel(tokens.source, t)}`,
    `${t[RSC.TOKENS_TOKENIZER_LABEL]}: ${amounts("chat", tokens.estimatedInput, tokens.estimatedOutput, t)}`
  );
  return lines;
}

/** 컨텍스트 크기의 상세: 토큰 · 글자 · 토크나이저, 건넨 자료. */
export function contextLines(usage: RunUsage, size: { tokens: number; chars: number }, materials: RunUsage["materials"], t: Texts): string[] {
  const lines = [`${formatCount(size.tokens)} ${t[RSC.TOKENS_SIZE_LABEL]} · ${formatCount(size.chars)} ${t[RSC.TOKENS_CHARS_TEXT]}`, `${t[RSC.TOKENS_TOKENIZER_LABEL]}: ${usage.tokenizer} (${sourceLabel("estimate", t)})`];
  if (materials.length > 0) {
    lines.push(`[${t[RSC.TOKENS_MATERIALS_HEADING]}]`);
    for (const entry of materials.slice(0, maxListed)) lines.push(`${entry.researcher}: ${part(t[RSC.TOKENS_COUNT_LABEL], entry.count)} · ${formatCount(entry.tokens)} ${t[RSC.TOKENS_SIZE_LABEL]}`);
    if (materials.length > maxListed) lines.push(`… +${formatCount(materials.length - maxListed)}`);
  }
  return lines;
}

/** 실행 목록의 상세: 서버 · 모델별 합계(그 줄에는 단계 · 요청이 없다). */
export function modelLines(kind: UsageKind, models: ModelTally[], t: Texts): string[] {
  const own = models.filter((model) => model.kind === kind);
  if (own.length === 0) return [];
  return [kindLabel(kind, t), ...own.flatMap((model) => [`${model.model} @ ${model.server ?? "?"}`, `  ${amounts(kind, model.input, model.output, t)} · ${part(t[RSC.TOKENS_CALLS_LABEL], model.calls)} · ${t[RSC.TOKENS_MEASURED_LABEL]} ${formatCount(model.measured)}/${formatCount(model.calls)}`])];
}
