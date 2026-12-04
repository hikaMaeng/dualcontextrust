import { Button } from "../../../../components/ui/button";
import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { DataProfileView } from "./data/index";
import type { DraftPatch } from "./model";
import { NeighborsView } from "./neighbors/index";
import { RSC } from "./resource";
import { SuggestionsView } from "./suggestions/index";

/** 1단계 초안: 데이터 프로필 → 이웃 대조 → 설명 · 키워드 제안(근거 포함, 받아들여야 반영). */
export function DraftSection({ store, onApply, t }: { store: RoutingStore; onApply: (patch: DraftPatch) => void; t: Texts }) {
  const state = useModel(store.assist).value;
  const draft = useModel(store.draft).value;
  return (
    <Section name="draft" title={t[RSC.RESEARCHERS_ROUTING_DRAFT_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_DRAFT_HINT_MESSAGE]}>
      <div className="flex flex-wrap gap-2">
        <Button type="button" variant="outline" size="sm" data-testid="routing-draft-profile-button" disabled={state.profileStatus === "running"} onClick={() => void store.assist.loadProfile()}>
          {t[RSC.RESEARCHERS_ROUTING_DRAFT_PROFILE_BUTTON]}
        </Button>
        <Button type="button" variant="outline" size="sm" data-testid="routing-draft-neighbors-button" disabled={state.neighborsStatus === "running"} onClick={() => void store.assist.loadNeighbors()}>
          {t[RSC.RESEARCHERS_ROUTING_DRAFT_NEIGHBORS_BUTTON]}
        </Button>
        <Button type="button" size="sm" data-testid="routing-draft-suggest-button" disabled={state.suggestStatus === "running"} onClick={() => void store.assist.suggest()}>
          {t[RSC.RESEARCHERS_ROUTING_DRAFT_SUGGEST_BUTTON]}
        </Button>
      </div>
      <StatusLine status={state.profileStatus} testId="routing-draft-profile" t={t} />
      {state.profile && <DataProfileView profile={state.profile} t={t} />}
      <StatusLine status={state.neighborsStatus} testId="routing-draft-neighbors" t={t} />
      {state.neighbors && <NeighborsView neighbors={state.neighbors} t={t} />}
      <StatusLine status={state.suggestStatus} testId="routing-draft-suggest" t={t} />
      {state.suggestStatus === "done" && (
        <SuggestionsView
          suggestions={state.suggestions}
          currentKeywords={draft.keywords}
          applied={state.applied}
          onApply={(index, patch) => {
            onApply(patch);
            store.assist.markApplied(index);
          }}
          t={t}
        />
      )}
    </Section>
  );
}
