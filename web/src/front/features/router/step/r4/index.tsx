import type { RouterStep } from "dualcontext_domain/common";
import { Checkbox, Select } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { r4Active, withEmbeddingText, withExamples, withScope, type EmbeddingText } from "./model";
import { RSC } from "./resource";

/**
 * R4 실험 옵션(기본 꺼짐, 비교 측정 뒤 채택 결정). 임베딩: 후보 글(이름 + 설명 + 키워드 | 조사원 routing.embeddingText) · 예시 질의 벡터.
 * LLM: 후보 줄에 조사원 routing.scope · exclude 붙이기. 키워드 단계에는 옵션이 없다. id 는 단계 편집기의 시험 훅 접두어다.
 */
export function R4Options({ id, step, onChange, t }: { id: string; step: RouterStep; onChange: (step: RouterStep) => void; t: Texts }) {
  if (step.type === "keyword") return null;
  return (
    <details data-testid={`${id}-r4`} data-active={r4Active(step)} className="grid gap-2 rounded-md border border-dashed border-line p-2 text-sm">
      <summary className="cursor-pointer text-muted">
        {t[RSC.ROUTER_STEP_R4_LEGEND_LABEL]}
        {r4Active(step) && <span role="status" className="ms-2 text-danger">{t[RSC.ROUTER_STEP_R4_ACTIVE_STATUS]}</span>}
      </summary>
      <p className="mt-2 max-w-3xl text-muted">{t[RSC.ROUTER_STEP_R4_HINT_MESSAGE]}</p>
      {step.type === "embedding" && (
        <div className="grid gap-2">
          <label className="grid max-w-md gap-1 text-muted">
            {t[RSC.ROUTER_STEP_R4_TEXT_LABEL]}
            <Select data-testid={`${id}-r4-text`} value={step.text ?? "combined"} onChange={(e) => onChange(withEmbeddingText(step, e.target.value as EmbeddingText))}>
              <option value="combined">{t[RSC.ROUTER_STEP_R4_TEXT_COMBINED_TEXT]}</option>
              <option value="embedding-text">{t[RSC.ROUTER_STEP_R4_TEXT_EMBEDDING_TEXT]}</option>
            </Select>
          </label>
          <label className="flex items-center gap-2">
            <Checkbox data-testid={`${id}-r4-examples`} checked={step.examples === true} onChange={(e) => onChange(withExamples(step, e.target.checked))} />
            {t[RSC.ROUTER_STEP_R4_EXAMPLES_LABEL]}
          </label>
          <p className="max-w-3xl text-muted">{t[RSC.ROUTER_STEP_R4_EXAMPLES_HINT_MESSAGE]}</p>
        </div>
      )}
      {step.type === "llm" && (
        <label className="flex items-center gap-2">
          <Checkbox data-testid={`${id}-r4-scope`} checked={step.scope === true} onChange={(e) => onChange(withScope(step, e.target.checked))} />
          {t[RSC.ROUTER_STEP_R4_SCOPE_LABEL]}
        </label>
      )}
    </details>
  );
}
