import { memo, useLayoutEffect, useEffect, useSyncExternalStore, useMemo } from "react";
import type { Researcher, ResearcherGroup, ResearcherDraft } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { DraftSection } from "./draft/index";
import { FindingsSection } from "./findings/index";
import { CheckSection } from "./funnel/index";
import { ImproveSection } from "./improve/index";
import { LintSection } from "./lint/index";
import { LiveSection } from "./live/index";
import { PreviewSection } from "./preview/index";
import { ProfileSection } from "./profile/index";
import { QueriesSection } from "./queries/index";
import { RSC } from "./resource";
import { StatsSection } from "./stats/index";
import { storeFor, storeKey } from "./store/index";

/**
 * 조사원 폼의 「라우팅」 카드. 순서: 정적 검사 → 초안(draft) → 라우팅 프로필 → 점검 질의(queries) → 임베딩 자동 재계산(live)
 * → 단일 질의 미리보기(preview) → 점검 작업(funnel) → 개선(improve) → 운영 통계(stats, 저장된 조사원) · 분석 기록(findings: 조사원 · 그룹 · 라우터).
 * 폼의 저장하지 않은 상태를 draft 로 받아 점검하고, 작성자가 받아들인 제안만 onApply 로 폼에 반영한다(자동 저장 없음).
 * 상태는 조사원별 상점(store/)에 있어 화면을 떠났다 와도 진행 중인 점검과 결과가 남는다.
 * API: dualcontext_domain 의 authoring/api.ts 계약(/authoring/*, /routing-queries*, /routing-findings*).
 */
export type RoutingCardProps = {
  draft: ResearcherDraft;
  researchers: Researcher[];
  groups: ResearcherGroup[];
  onApply: (patch: Partial<Pick<ResearcherDraft, "description" | "keywords" | "routing">>) => void;
  t: Texts;
};

export function RoutingCard({ draft, onApply, researchers, groups, t }: RoutingCardProps) {
  const key = storeKey(draft);
  // 상점은 조사원(키)마다 하나다. 초안 내용 변화는 아래 setDraft 가 전한다.
  const store = useMemo(() => storeFor(draft), [key]);
  useLayoutEffect(() => store.setDraft(draft), [store, draft]);
  useEffect(() => void store.start(researchers, groups), [store, researchers, groups]);
  return <RoutingSections store={store} onApply={onApply} t={t} />;
}

type SectionProps = Pick<RoutingCardProps, "onApply" | "t"> & { store: ReturnType<typeof storeFor> };

function Profile({ store, onApply, t }: SectionProps) {
  const routing = useSyncExternalStore(store.draft.subscribe, () => store.draft.value.routing);
  return <ProfileSection routing={routing} onApply={(routing) => onApply({ routing })} t={t} />;
}

const RoutingSections = memo(function RoutingSections({ store, onApply, t }: SectionProps) {

  return (
    <fieldset data-testid="researcher-routing-card" className="grid gap-3 rounded-md border border-line p-3">
      <legend className="px-1 text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_TITLE_TEXT]}</legend>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_HINT_MESSAGE]}</p>
      <LintSection store={store} t={t} />
      <DraftSection store={store} onApply={onApply} t={t} />
      <Profile store={store} onApply={onApply} t={t} />
      <QueriesSection store={store} t={t} />
      <LiveSection store={store} t={t} />
      <PreviewSection store={store} t={t} />
      <CheckSection store={store} t={t} />
      <ImproveSection store={store} onApply={onApply} t={t} />
      {store.draft.value.id !== null && <StatsSection store={store} t={t} />}
      <FindingsSection store={store} t={t} />
    </fieldset>
  );
});
