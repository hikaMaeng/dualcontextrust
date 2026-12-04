import { usageScopes, type Composition, type ShareRow } from "dualcontext_domain/common";
import type { Texts } from "../../../i18n";
import { formatCount } from "../../token-usage/format";
import { stageLabel } from "../../token-usage/stage";
import { scopeLabel } from "../labels";
import { compareRows, percent, perRun, tokensOf } from "../model";
import { RSC } from "../resource";
import { Table, type Row } from "../table";

type Props = { a: Composition; b: Composition; nodeName: (key: string) => string; t: Texts };

const signed = (value: number) => (value > 0 ? `+${formatCount(value)}` : formatCount(value));

/** 두 묶음의 비교. 실행 수가 다를 수 있으므로 토큰은 모두 실행 하나당 값이고 비중은 각 묶음 안의 값이다. 차이 = B - A. */
export function CompositionCompare({ a, b, nodeName, t }: Props) {
  const head = (label: string) => [label, `A ${t[RSC.COMPOSITION_PERRUN_LABEL]}`, `A ${t[RSC.COMPOSITION_SHARE_LABEL]}`, `B ${t[RSC.COMPOSITION_PERRUN_LABEL]}`, `B ${t[RSC.COMPOSITION_SHARE_LABEL]}`, t[RSC.COMPOSITION_DELTA_LABEL]];
  const rows = (left: ShareRow[], right: ShareRow[], name: (key: string) => string): Row[] =>
    compareRows(left, a.runs, right, b.runs).map((row) => ({
      key: row.key,
      data: { "data-a": row.a.tokens, "data-b": row.b.tokens, "data-delta": row.delta },
      cells: [name(row.key), formatCount(row.a.tokens), percent(row.a.share), formatCount(row.b.tokens), percent(row.b.share), signed(row.delta)]
    }));
  const scopes: Row[] = usageScopes.map((scope) => {
    const left = perRun(tokensOf(a.chat[scope]), a.runs);
    const right = perRun(tokensOf(b.chat[scope]), b.runs);
    return { key: scope, data: { "data-a": left, "data-b": right, "data-delta": right - left }, cells: [scopeLabel(scope, t), formatCount(left), formatCount(right), signed(right - left)] };
  });
  const context = [perRun(a.contextTokens, a.runs), perRun(b.contextTokens, b.runs)];
  scopes.push({ key: "context", data: { "data-a": context[0], "data-b": context[1], "data-delta": context[1] - context[0] }, cells: [t[RSC.COMPOSITION_CONTEXT_LABEL], formatCount(context[0]), formatCount(context[1]), signed(context[1] - context[0])] });

  return (
    <div data-testid="composition-compare" className="grid gap-2">
      <p className="text-sm text-muted">{t[RSC.COMPOSITION_BASIS_MESSAGE]}</p>
      <Table caption={t[RSC.COMPOSITION_SCOPES_HEADING]} testId="compare-scopes" rowTestId="compare-scope-row" head={[t[RSC.COMPOSITION_SCOPE_LABEL], `A ${t[RSC.COMPOSITION_PERRUN_LABEL]}`, `B ${t[RSC.COMPOSITION_PERRUN_LABEL]}`, t[RSC.COMPOSITION_DELTA_LABEL]]} rows={scopes} />
      <Table caption={t[RSC.COMPOSITION_STAGES_HEADING]} testId="compare-stages" rowTestId="compare-stage-row" head={head(t[RSC.COMPOSITION_STAGE_LABEL])} rows={rows(a.stages, b.stages, (key) => stageLabel(key, t))} />
      <Table caption={t[RSC.COMPOSITION_NODES_HEADING]} testId="compare-nodes" rowTestId="compare-node-row" head={head(t[RSC.COMPOSITION_NODE_LABEL])} rows={rows(a.nodes, b.nodes, nodeName)} />
      {a.routers.length + b.routers.length > 0 && <Table caption={t[RSC.COMPOSITION_ROUTERS_HEADING]} testId="compare-routers" rowTestId="compare-router-row" head={head(t[RSC.COMPOSITION_ROUTER_LABEL])} rows={rows(a.routers, b.routers, (key) => key)} />}
    </div>
  );
}
