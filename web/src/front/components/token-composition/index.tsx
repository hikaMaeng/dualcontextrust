import { usageScopes, type Composition, type ShareRow } from "dualcontext_domain/common";
import type { Texts } from "../../i18n";
import { formatCount } from "../token-usage/format";
import { RSC as TOKENS } from "../token-usage/resource";
import { stageLabel } from "../token-usage/stage";
import { fitLabel, scopeLabel } from "./labels";
import { matrixOf, percent, tokensOf } from "./model";
import { RSC } from "./resource";
import { Share, Table } from "./table";

type Props = { composition: Composition; /** 노드 키를 사람이 읽는 이름으로. */ nodeName: (key: string) => string; t: Texts };

/**
 * 토큰 구성 한쪽: 범위(생성 · 비교 답변 · 기록 검색) → 공정별 · 노드별 비중 → 노드 × 공정 → 효과(라우터가 고른 수, 조사원 자료, 크기 맞춤).
 * 비중은 컨텍스트를 만드는 데 쓴 채팅 토큰(입력 + 출력) 안에서 낸다. 추론은 출력에 포함된 값이다.
 */
export function TokenComposition({ composition, nodeName, t }: Props) {
  const share = (value: number) => <Share share={value} text={percent(value)} />;
  const tokenHead = [t[RSC.COMPOSITION_SHARE_LABEL], t[RSC.COMPOSITION_TOKENS_LABEL], t[RSC.COMPOSITION_CHATINPUT_LABEL], t[RSC.COMPOSITION_CHATOUTPUT_LABEL], t[TOKENS.TOKENS_REASONING_LABEL], t[TOKENS.TOKENS_CALLS_LABEL]];
  const shareRows = (rows: ShareRow[], name: (key: string) => string) =>
    rows.map((row) => ({
      key: row.key,
      data: { "data-share": row.share, "data-input": row.input, "data-output": row.output, "data-reasoning": row.reasoning, "data-calls": row.calls },
      cells: [name(row.key), share(row.share), formatCount(tokensOf(row)), formatCount(row.input), formatCount(row.output), formatCount(row.reasoning), formatCount(row.calls)]
    }));
  const matrix = matrixOf(composition);
  const stageName = (key: string) => stageLabel(key, t);

  return (
    <div data-testid="token-composition" data-runs={composition.runs} className="grid gap-2">
      <p className="text-sm text-muted">{t[RSC.COMPOSITION_BASIS_MESSAGE]}</p>
      <Table
        caption={t[RSC.COMPOSITION_SCOPES_HEADING]}
        testId="composition-scopes"
        rowTestId="composition-scope-row"
        head={[t[RSC.COMPOSITION_SCOPE_LABEL], t[RSC.COMPOSITION_CHATINPUT_LABEL], t[RSC.COMPOSITION_CHATOUTPUT_LABEL], t[RSC.COMPOSITION_EMBEDDING_LABEL], t[TOKENS.TOKENS_CALLS_LABEL]]}
        rows={usageScopes.map((scope) => {
          const chat = composition.chat[scope];
          const embedding = composition.embedding[scope];
          return {
            key: scope,
            data: { "data-input": chat.input, "data-output": chat.output, "data-embedding": embedding.input },
            cells: [scopeLabel(scope, t), formatCount(chat.input), formatCount(chat.output), formatCount(embedding.input), formatCount(chat.calls + embedding.calls)]
          };
        })}
      />
      {composition.stages.length === 0 ? (
        <p data-testid="composition-none" className="text-sm text-muted">{t[RSC.COMPOSITION_NONE_MESSAGE]}</p>
      ) : (
        <>
          <Table caption={t[RSC.COMPOSITION_STAGES_HEADING]} testId="composition-stages" rowTestId="composition-stage-row" head={[t[RSC.COMPOSITION_STAGE_LABEL], ...tokenHead]} rows={shareRows(composition.stages, stageName)} />
          <Table caption={t[RSC.COMPOSITION_NODES_HEADING]} testId="composition-nodes" rowTestId="composition-node-row" head={[t[RSC.COMPOSITION_NODE_LABEL], ...tokenHead]} rows={shareRows(composition.nodes, nodeName)} />
          <Table
            caption={t[RSC.COMPOSITION_MATRIX_HEADING]}
            testId="composition-matrix"
            rowTestId="composition-matrix-row"
            head={[t[RSC.COMPOSITION_NODE_LABEL], ...matrix.stages.map(stageName), t[RSC.COMPOSITION_SHARE_LABEL]]}
            rows={matrix.rows.map((row) => ({
              key: row.node,
              data: { "data-share": row.share },
              cells: [nodeName(row.node), ...matrix.stages.map((stage) => (stage in row.cells ? percent(row.cells[stage]) : "-")), percent(row.share)]
            }))}
          />
        </>
      )}
      {composition.routers.length > 0 && (
        <>
          <Table
            caption={t[RSC.COMPOSITION_ROUTERS_HEADING]}
            testId="composition-routers"
            rowTestId="composition-router-row"
            head={[t[RSC.COMPOSITION_ROUTER_LABEL], t[RSC.COMPOSITION_SHARE_LABEL], t[RSC.COMPOSITION_TOKENS_LABEL], t[TOKENS.TOKENS_CALLS_LABEL], t[RSC.COMPOSITION_JUDGED_LABEL], t[RSC.COMPOSITION_CANDIDATES_LABEL], t[RSC.COMPOSITION_SELECTED_LABEL], t[RSC.COMPOSITION_EMPTY_LABEL]]}
            rows={composition.routers.map((row) => ({
              key: row.key,
              data: { "data-share": row.share, "data-judged": row.judged, "data-candidates": row.candidates, "data-selected": row.selected, "data-empty": row.empty, "data-tokens": tokensOf(row) },
              cells: [row.key, share(row.share), formatCount(tokensOf(row)), formatCount(row.calls), formatCount(row.judged), formatCount(row.candidates), formatCount(row.selected), formatCount(row.empty)]
            }))}
          />
          <p className="text-xs text-muted">{t[RSC.COMPOSITION_ROUTERS_MESSAGE]}</p>
        </>
      )}
      {composition.materials.length > 0 && (
        <Table
          caption={t[RSC.COMPOSITION_MATERIALS_HEADING]}
          testId="composition-materials"
          rowTestId="composition-material-row"
          head={[t[RSC.COMPOSITION_RESEARCHER_LABEL], t[RSC.COMPOSITION_MATERIALNODES_LABEL], t[RSC.COMPOSITION_MATERIALCOUNT_LABEL], t[RSC.COMPOSITION_MATERIALTOKENS_LABEL]]}
          rows={composition.materials.map((row) => ({ key: row.key, data: { "data-tokens": row.tokens }, cells: [row.key, formatCount(row.nodes), formatCount(row.count), formatCount(row.tokens)] }))}
        />
      )}
      {composition.fits.length > 0 && (
        <Table
          caption={t[RSC.COMPOSITION_FITS_HEADING]}
          testId="composition-fits"
          rowTestId="composition-fit-row"
          head={[t[RSC.COMPOSITION_FITKIND_LABEL], t[RSC.COMPOSITION_FITCOUNT_LABEL], t[RSC.COMPOSITION_BEFORE_LABEL], t[RSC.COMPOSITION_AFTER_LABEL]]}
          rows={composition.fits.map((row) => ({ key: row.key, data: { "data-before": row.before, "data-after": row.after }, cells: [fitLabel(row.key, t), formatCount(row.count), formatCount(row.before), formatCount(row.after)] }))}
        />
      )}
      <p data-testid="composition-context" data-tokens={composition.contextTokens} className="text-sm">{t[RSC.COMPOSITION_CONTEXT_LABEL]}: <span className="tabular-nums">{formatCount(composition.contextTokens)}</span></p>
    </div>
  );
}
