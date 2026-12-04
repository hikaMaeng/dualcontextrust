// R4 라우터 단계 옵션(측정 후 채택을 정하는 실험, 기본 꺼짐)의 순수 로직. 기본값으로 돌리면 필드를 지워 저장 모양이 옛 단계와 같게 한다.
import type { RouterStep } from "dualcontext_domain/common";

type EmbeddingStep = Extract<RouterStep, { type: "embedding" }>;
type LlmStep = Extract<RouterStep, { type: "llm" }>;
export type EmbeddingText = NonNullable<EmbeddingStep["text"]>;

/** 임베딩 단계의 후보 글. "combined"(기본)이면 필드를 지운다. */
export function withEmbeddingText(step: EmbeddingStep, text: EmbeddingText): EmbeddingStep {
  const { text: _text, ...rest } = step;
  return text === "combined" ? rest : { ...rest, text };
}

/** 임베딩 단계의 예시 질의 벡터 모드. 끄면 필드를 지운다. */
export function withExamples(step: EmbeddingStep, on: boolean): EmbeddingStep {
  const { examples: _examples, ...rest } = step;
  return on ? { ...rest, examples: true } : rest;
}

/** LLM 단계의 범위 · 제외 조건 표시. 끄면 필드를 지운다. */
export function withScope(step: LlmStep, on: boolean): LlmStep {
  const { scope: _scope, ...rest } = step;
  return on ? { ...rest, scope: true } : rest;
}

/** 이 단계에 켜진 R4 옵션이 있는가(기본값과 다른가). */
export function r4Active(step: RouterStep): boolean {
  if (step.type === "embedding") return (step.text !== undefined && step.text !== "combined") || step.examples === true;
  if (step.type === "llm") return step.scope === true;
  return false;
}
