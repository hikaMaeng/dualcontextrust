import { useState } from "react";
import type { ResearcherRoutingProfile } from "dualcontext_domain/common";
import { Field } from "../../../../components/layout";
import { Input, Textarea } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { Section } from "../section/index";
import { maxExamples, parseExamples, sameList, withField } from "./model";
import { RSC } from "./resource";

/**
 * 조사원 라우팅 프로필(R4 실험 필드) 편집. 라우터 단계 옵션(임베딩 「후보 글」 · 「예시 질의」, LLM 「범위 · 제외」)을 켠 라우터만 읽는다.
 * 고치면 바로 폼에 반영되고(onApply) 저장은 폼 저장과 함께다. 임베딩 자동 재계산도 이 값을 따라 다시 돈다.
 */
export function ProfileSection({ routing, onApply, t }: { routing: ResearcherRoutingProfile | null | undefined; onApply: (routing: ResearcherRoutingProfile | null) => void; t: Texts }) {
  // 예시 질의 입력 중의 글(빈 줄 · 끝 줄바꿈 포함). 폼에는 해석한 목록만 간다. 수명: 이 컴포넌트.
  const [examples, setExamples] = useState((routing?.examples ?? []).join("\n"));
  const count = parseExamples(examples).length;
  return (
    <Section name="profile" title={t[RSC.RESEARCHERS_ROUTING_PROFILE_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_PROFILE_HINT_MESSAGE]}>
      <Field label={t[RSC.RESEARCHERS_ROUTING_PROFILE_EMBEDDINGTEXT_LABEL]}>
        <Textarea data-testid="routing-profile-embedding-text" className="min-h-20 font-sans" value={routing?.embeddingText ?? ""} onChange={(e) => onApply(withField(routing, "embeddingText", e.target.value))} />
      </Field>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t[RSC.RESEARCHERS_ROUTING_PROFILE_SCOPE_LABEL]}>
          <Input data-testid="routing-profile-scope" value={routing?.scope ?? ""} onChange={(e) => onApply(withField(routing, "scope", e.target.value))} />
        </Field>
        <Field label={t[RSC.RESEARCHERS_ROUTING_PROFILE_EXCLUDE_LABEL]}>
          <Input data-testid="routing-profile-exclude" value={routing?.exclude ?? ""} onChange={(e) => onApply(withField(routing, "exclude", e.target.value))} />
        </Field>
      </div>
      <Field label={t[RSC.RESEARCHERS_ROUTING_PROFILE_EXAMPLES_LABEL]}>
        <Textarea
          data-testid="routing-profile-examples"
          className="min-h-24 font-sans"
          value={examples}
          onChange={(e) => {
            setExamples(e.target.value);
            onApply(withField(routing, "examples", parseExamples(e.target.value)));
          }}
        />
      </Field>
      <p className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_PROFILE_EXAMPLES_COUNT_LABEL]}: <span data-testid="routing-profile-examples-count" className="font-mono">{count}/{maxExamples}</span></p>
    </Section>
  );
}
