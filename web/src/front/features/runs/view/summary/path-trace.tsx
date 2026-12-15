import type { PlanTrace } from "dualcontext_domain/common";
import type { Texts } from "../../../../i18n";
import { RSC as COMMON } from "../../../../resource";
import { pathSwitches, RSC } from "../../../plan/graph/resource";
import { RSC as GAPS } from "../../../plan/gap/resource";

export function PathTrace({ plan, t }: { plan: PlanTrace; t: Texts }) {
  const { path, evidence, presentation, evaluation } = plan;
  const checks = presentation?.verification ?? [];
  const turns = (plan.rounds ?? []).flatMap(({ round, reinforcement }) => reinforcement ? [{ round, ...reinforcement }] : []);
  if (!path && !evidence && !checks.length && !turns.length) return null;
  const supplementary = evidence?.supplementary;
  const revision = path?.revision?.match(/(?:^|\/project-graph\/)([a-f0-9]{64})$/)?.[1];
  const skipped = (plan.rounds ?? []).flatMap((round) => (round.skippedItems ?? []).map(({ index, reason }) => ({
    round: round.round, reason, name: round.evaluation?.missing[index]?.name ?? "#" + (index + 1)
  })));
  const groups = [
    { label: t[RSC.GRAPH_REQUIRED_LABEL], ids: evidence?.requiredIds ?? [], group: evidence },
    { label: t[RSC.GRAPH_SUPPLEMENTARY_LABEL], ids: supplementary?.requestedIds ?? [], group: supplementary }
  ];
  return (
    <details data-testid="graph-trace" className="min-w-0 rounded-md border border-line p-3 text-sm">
      <summary className="cursor-pointer break-words">
        {t[RSC.GRAPH_TRACE_LABEL]} · {path?.name ?? t[RSC.GRAPH_DEFAULT_TEXT]}
        {groups.filter(({ group }) => group).map(({ label, ids, group }) => (
          <span key={label} className="ms-3 whitespace-nowrap text-muted">{label} {group?.supported.length}/{ids.length}</span>
        ))}
      </summary>
      {path && <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs">
        <span>{t[RSC.GRAPH_REVISION_LABEL]} · {revision
          ? <a href={"#plan/graph/" + revision} className="break-all font-mono underline">{path.revision}</a>
          : <code className="break-all">{path.revision ?? t[RSC.GRAPH_DEFAULT_TEXT]}</code>}</span>
        <span>{t[COMMON.APP_NAV_SETTINGS_BUTTON]} #{path.settingsRevision ?? "—"}</span>
        <span>{path.mode} · gapCheck {path.gapCheck}</span>
        {pathSwitches.map(({ key, label, inherited }) => path[key] !== undefined && (
          <span key={key} data-testid={"trace-" + key}>
            {t[label]}{" · "}{path[key] === null ? t[inherited] : t[path[key] ? GAPS.PLAN_GAP_ON_TEXT : GAPS.PLAN_GAP_OFF_TEXT]}
          </span>
        ))}
        {path.reasoningEffort && <span>{t[RSC.GRAPH_REASONING_LABEL]} · {path.reasoningEffort}</span>}
        <span>{t[COMMON.APP_NAV_WRITERS_BUTTON]} · {path.writer === "verified" ? t[RSC.GRAPH_VERIFY_TEXT] : path.writer} {path.writerId != null && "#" + path.writerId}</span>
      </div>}
      {presentation && <p className="mt-2 font-mono text-xs" dir="ltr">
        {presentation.status}
        {presentation.evidenceBytes != null && <span> · evidence {presentation.evidenceBytes} B · +{presentation.addedBytes} B</span>}
      </p>}
      {checks.length > 0 && <section data-testid="trace-verification" className="mt-3 break-words">
        <h4 className="font-semibold">{t[RSC.GRAPH_VERIFICATION_LABEL]} · #{presentation?.round}</h4>
        <ol className="divide-y divide-line">
          {checks.map((entry, index) => (
            <li key={index} className="grid gap-1 py-1">
              <span className={entry.reason ? "text-danger" : "text-muted"}>
                {entry.status} {entry.reason} {entry.sources?.map((id) => "[S" + id + "]").join(" ")}
              </span>
              {entry.expression && <code dir="ltr">{entry.expression} = {entry.result}</code>}
              {entry.operandSources && <div className="flex flex-wrap gap-x-4 text-xs text-muted" dir="ltr">
                {Object.entries(entry.operandSources).map(([number, sources]) => (
                  <span key={number}>{number} → {sources.map((id) => "[S" + id + "]").join(" ")}</span>
                ))}
              </div>}
            </li>
          ))}
        </ol>
      </section>}
      {evaluation && <p className="mt-2 font-mono text-xs" dir="ltr">evaluation {evaluation.stop} · coverage {evaluation.coverage}</p>}
      {turns.map((turn) => (
        <section key={turn.round} data-testid="trace-reinforcement" className="mt-3 break-words">
          <h4 className="font-semibold">{t[RSC.GRAPH_REINFORCEMENT_LABEL]} · #{turn.round} {turn.status}
            {turn.beforeCitations != null && turn.afterCitations != null && <span className="ms-2 text-xs" dir="ltr">
              [S] {turn.beforeCitations} → {turn.afterCitations}
            </span>}
          </h4>
          <ul className="divide-y divide-line">
            {turn.targets.map(({ itemId, targetId, anchor }) => {
              const rejected = turn.rejectedItems.find((row) => row.id === itemId);
              return <li key={itemId} className="flex flex-wrap items-baseline gap-x-3 py-1">
                <code dir="ltr">{itemId} → {targetId}</code>
                <q>{anchor}</q>
                {turn.acceptedItemIds.includes(itemId) && <span>{t[RSC.GRAPH_ACCEPTED_LABEL]}</span>}
                {turn.restoredTargetIds?.includes(targetId) && <span>{t[RSC.GRAPH_RESTORED_LABEL]}</span>}
                {rejected && <span className="text-danger">{t[RSC.GRAPH_REJECTED_LABEL]} · {rejected.reason}</span>}
              </li>;
            })}
          </ul>
        </section>
      ))}
      {groups.map(({ label, ids, group }) => !group || !ids.length ? null : (
        <section key={label} className="mt-3">
          <h4 className="font-semibold">{label}</h4>
          <ul className="divide-y divide-line">
            {ids.map((id) => {
              const item = plan.items.find((row) => row.id === id);
              const omission = group.omitted.find((row) => row.id === id);
              return <li key={id} className="grid gap-1 py-2">
                <span className="break-words"><code>{id}</code> · {item?.name}
                  <span className={omission ? "ms-3 text-danger" : "ms-3 text-muted"}>{omission?.reason ?? (group.supported.includes(id) ? "✓" : "—")}</span>
                </span>
                {item?.pairs?.map((pair, index) => (
                  <span key={index} className="text-xs text-muted">
                    {pair.researcher} ({pair.materialCount}) → {pair.procedure ?? "—"} · {pair.procedureRouting}
                  </span>
                ))}
              </li>;
            })}
          </ul>
        </section>
      ))}
      {skipped.length > 0 && <section className="mt-3">
        <h4 className="font-semibold">{t[RSC.GRAPH_SKIPPED_LABEL]}</h4>
        {skipped.map(({ round, name, reason }, index) => <p key={index}>#{round} · {name} · <code>{reason}</code></p>)}
      </section>}
    </details>
  );
}
