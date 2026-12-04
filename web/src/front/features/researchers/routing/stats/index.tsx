import { Button } from "../../../../components/ui/button";
import type { Texts } from "../../../../i18n";
import { formatRate } from "../funnel/model";
import { useModel } from "../kit/use-model";
import { hasQuery } from "../queries/model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { RSC } from "./resource";

/** 5단계 운영 피드백: 최근 실행의 선택 수 · 자료 0 비율 · 기준값 근처 탈락 질의. 탈락 질의는 「골랐어야 함」 실제 질의로 바로 더할 수 있다. */
export function StatsSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const { stats, status } = useModel(store.stats).value;
  const items = useModel(store.queries).value.items;
  const draft = useModel(store.draft).value;
  return (
    <Section name="stats" title={t[RSC.RESEARCHERS_ROUTING_STATS_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_STATS_HINT_MESSAGE]}>
      <div>
        <Button type="button" variant="outline" size="sm" data-testid="routing-stats-reload" disabled={status === "running"} onClick={() => void store.stats.load()}>{t[RSC.RESEARCHERS_ROUTING_STATS_RELOAD_BUTTON]}</Button>
      </div>
      <StatusLine status={status} testId="routing-stats" t={t} />
      {stats && (
        <div data-testid="routing-stats-result" className="grid gap-2 text-sm">
          <dl className="grid gap-0.5">
            <div><dt className="inline text-muted">{t[RSC.RESEARCHERS_ROUTING_STATS_WINDOW_LABEL]}: </dt><dd className="inline font-mono">{stats.window.runs}{stats.window.from ? ` · ${stats.window.from.slice(0, 10)} ~ ${(stats.window.to ?? "").slice(0, 10)}` : ""}</dd></div>
            <div><dt className="inline text-muted">{t[RSC.RESEARCHERS_ROUTING_STATS_SELECTED_LABEL]}: </dt><dd data-testid="routing-stats-selected" className="inline font-mono">{stats.selected}</dd></div>
            <div><dt className="inline text-muted">{t[RSC.RESEARCHERS_ROUTING_STATS_ZERO_LABEL]}: </dt><dd data-testid="routing-stats-zero" className="inline font-mono">{formatRate(stats.zeroMaterialRate)}</dd></div>
          </dl>
          {stats.nearMisses.length > 0 && (
            <ul aria-label={t[RSC.RESEARCHERS_ROUTING_STATS_NEARMISS_LABEL]} className="grid gap-1">
              {stats.nearMisses.map((miss) => {
                const added = hasQuery(items, miss.query);
                return (
                  <li key={`${miss.runId}-${miss.query}`} data-testid="routing-stats-nearmiss" data-run-id={miss.runId} className="flex flex-wrap items-center gap-2">
                    <span>{miss.query}</span>
                    <span className="font-mono text-muted">{miss.score.toFixed(3)} / {miss.threshold} · #{miss.runId}</span>
                    {added ? (
                      <span role="status" className="text-muted">{t[RSC.RESEARCHERS_ROUTING_STATS_ADDED_STATUS]}</span>
                    ) : (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        data-testid="routing-stats-nearmiss-add"
                        onClick={() => void store.queries.add([{ researcherId: draft.id, text: miss.query, kind: "real", purpose: "tune", expect: "select", expectedOthers: [], source: { generator: "log", runId: miss.runId } }])}
                      >
                        {t[RSC.RESEARCHERS_ROUTING_STATS_ADD_BUTTON]}
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </Section>
  );
}
