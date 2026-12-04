import { TokenBadges } from "../../../../components/token-usage/badge";
import { Button } from "../../../../components/ui/button";
import type { Texts } from "../../../../i18n";
import { MetricsView } from "../funnel/metrics/index";
import { FunnelTable } from "../funnel/table/index";
import { useModel } from "../kit/use-model";
import { Section, StatusLine } from "../section/index";
import type { RoutingStore } from "../store/index";
import { RSC } from "./resource";

/**
 * 임베딩 단계 자동 재계산 결과: 설명 · 키워드 · 라우팅 프로필 · 질의를 고치면 입력이 멈춘 뒤 다시 계산한다(이전 계산은 취소).
 * 저장 값 · 임베딩 캐시는 바뀌지 않는다(서버가 메모리에서만 계산).
 */
export function LiveSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const live = useModel(store.live).value;
  useModel(store.draft);
  useModel(store.queries);
  const key = store.liveKey();
  const outdated = live.computedFor !== null && live.computedFor !== key;
  const result = live.embedding;

  return (
    <Section name="live" title={t[RSC.RESEARCHERS_ROUTING_LIVE_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_LIVE_HINT_MESSAGE]}>
      <div className="flex flex-wrap items-center gap-3" data-testid="routing-live-state" data-status={live.status} data-started={live.started} data-aborted={live.aborted}>
        {live.status === "pending" && <p role="status" data-testid="routing-live-pending" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_PENDING_STATUS]}</p>}
        {live.status === "running" && <p role="status" data-testid="routing-live-running" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_RUNNING_STATUS]}</p>}
        {outdated && live.status !== "running" && <p role="status" data-testid="routing-live-outdated" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_OUTDATED_STATUS]}</p>}
        {result && <span className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_MS_LABEL]}: <span className="font-mono">{result.ms}</span></span>}
        {result?.usage && (
          <span className="text-sm">
            <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_USAGE_LABEL]}: </span>
            <TokenBadges entries={result.usage.entries} requests={result.usage.requests} testId="routing-live-usage" t={t} />
          </span>
        )}
        <Button type="button" variant="outline" size="sm" data-testid="routing-live-refresh" disabled={live.status === "running"} onClick={() => void store.live.refresh(key)}>
          {t[RSC.RESEARCHERS_ROUTING_LIVE_REFRESH_BUTTON]}
        </Button>
      </div>
      <StatusLine status={live.status === "failed" ? "failed" : "idle"} testId="routing-live" t={t} />
      {result ? (
        <>
          <MetricsView result={result} testId="routing-live-metrics" t={t} />
          <FunnelTable rows={result.rows} testId="routing-live-table" t={t} />
        </>
      ) : (
        live.status === "done" && <p data-testid="routing-live-empty" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LIVE_EMPTY_MESSAGE]}</p>
      )}
    </Section>
  );
}
