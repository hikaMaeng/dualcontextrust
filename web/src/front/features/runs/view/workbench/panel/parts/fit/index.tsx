import type { LlmCall } from "dualcontext_domain/common";
import { FitList } from "../../../../../../../components/budget";
import { RSC } from "../../../../../../../components/budget/resource";
import { formatCount } from "../../../../../../../components/token-usage/format";
import type { Texts } from "../../../../../../../i18n";
import type { RunDetail } from "../../../../../../../lib/run";
import { CallList } from "../calls";
import { Section } from "../section";

type Props = { run: RunDetail; nodeKey: string; calls: LlmCall[] | undefined; testId: string; t: Texts };

/**
 * 이 노드의 컨텍스트 예산: 정해진 출력 상한과, 이 노드에서 상한에 맞추려고 한 일(방법 · 토큰 · 지킨 표기)과 그때 부른 축약 호출.
 * 상한도 맞춘 기록도 없으면(예산을 쓰지 않은 실행 · 옛 실행) 그리지 않는다.
 */
export function NodeFit({ run, nodeKey, calls, testId, t }: Props) {
  const budget = run.budget;
  const cap = budget?.caps[nodeKey];
  const fits = (budget?.fits ?? []).filter((fit) => fit.node === nodeKey);
  if (cap === undefined && fits.length === 0) return null;
  return (
    <>
      <Section title={t[RSC.BUDGET_HEADING]} testId={testId}>
        {cap !== undefined && <p data-testid="budget-node-cap" data-cap={cap} className="tabular-nums">{t[RSC.BUDGET_NODECAP_LABEL]}: {formatCount(cap)}</p>}
        {fits.length > 0 ? <FitList fits={fits} testId="budget-node-fits" t={t} /> : <p className="text-muted">{t[RSC.BUDGET_FITS_EMPTY_MESSAGE]}</p>}
      </Section>
      {calls && calls.length > 0 && <CallList calls={calls} testId={`${testId}-calls`} title={t[RSC.BUDGET_FITCALLS_LABEL]} t={t} />}
    </>
  );
}
