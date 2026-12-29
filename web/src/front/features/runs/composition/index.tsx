import { useEffect, useMemo, useState, type FormEvent } from "react";
import { parseRunIds, type CompositionReport, type CompositionSide } from "dualcontext_domain/common";
import { Button } from "../../../components/ui/button";
import { Input } from "../../../components/ui/input";
import { TokenComposition } from "../../../components/token-composition";
import { CompositionCompare } from "../../../components/token-composition/compare";
import { nodeKindLabel } from "../../../components/token-composition/labels";
import type { Texts } from "../../../i18n";
import { api } from "../../../lib/api";
import { RSC as ROOT } from "../../../resource";
import { compositionHash, LIST_HASH, viewHash } from "../route";
import { RSC } from "./resource";
import { compositionPath } from "./path";

/**
 * 여러 실행의 토큰 구성(`#runs/composition/<A>/<B>`): 실행 번호 묶음 A 를 합쳐 보고, B 를 주면 실행당 값으로 비교한다.
 * 조회 조건은 주소에 있어 그대로 다시 열 수 있다.
 */
export function RunComposition({ a, b, t }: { a: string; b: string; t: Texts }) {
  const [draft, setDraft] = useState({ a, b });
  const [report, setReport] = useState<CompositionReport | null>(null);
  const [failed, setFailed] = useState(false);
  const invalid = (draft.a.trim() !== "" && !parseRunIds(draft.a)) || (draft.b.trim() !== "" && !parseRunIds(draft.b));

  useEffect(() => {
    setDraft({ a, b });
    setReport(null);
    setFailed(false);
    if (!parseRunIds(a)) return;
    let live = true;
    api<CompositionReport>(compositionPath(a, b))
      .then((found) => live && setReport(found))
      .catch(() => live && setFailed(true));
    return () => void (live = false);
  }, [a, b]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!invalid && draft.a.trim() !== "") window.location.hash = compositionHash(draft.a.trim(), draft.b.trim());
  };
  const runs = (side: CompositionSide, name: "A" | "B") => (
    <div data-testid={`composition-runs-${name}`} data-count={side.runs.length} className="grid gap-1 text-sm">
      <p>
        <strong>{name}</strong> · {t[RSC.RUNS_COMPOSITION_COUNT_LABEL]} {side.runs.length}
        {side.missing.length > 0 && <span data-testid="composition-missing" className="ms-3 text-danger">{t[RSC.RUNS_COMPOSITION_MISSING_ALERT]}: {side.missing.join(", ")}</span>}
      </p>
      <ul className="flex flex-wrap gap-2">
        {side.runs.map((run) => (
          <li key={run.id} data-testid="composition-run" data-id={run.id} data-total={run.total}>
            <a className="rounded border border-line px-1.5 py-0.5 tabular-nums underline-offset-4 hover:underline" href={viewHash(run.id)} title={run.query}>
              #{run.id} · {run.mode}{run.size ? ` · ${run.size}` : ""} · {run.total.toLocaleString()}
            </a>
          </li>
        ))}
      </ul>
    </div>
  );

  const result = useMemo(() => report && (
    <section aria-label={t[RSC.RUNS_COMPOSITION_RESULT_LABEL]} data-testid="composition-result" className="grid gap-3">
      {runs(report.a, "A")}
      {report.b && runs(report.b, "B")}
      {report.b ? (
        <CompositionCompare a={report.a.composition} b={report.b.composition} nodeName={(key) => nodeKindLabel(key, t)} t={t} />
      ) : (
        <TokenComposition composition={report.a.composition} nodeName={(key) => nodeKindLabel(key, t)} t={t} />
      )}
    </section>
  ), [report, t]);

  return (
    <div className="grid gap-4">
      <a className="text-sm underline underline-offset-4" href={LIST_HASH}>{t[RSC.RUNS_COMPOSITION_BACK_BUTTON]}</a>
      <h2 className="text-lg font-semibold">{t[RSC.RUNS_COMPOSITION_HEADING_TEXT]}</h2>
      <form aria-label={t[RSC.RUNS_COMPOSITION_HEADING_TEXT]} data-testid="composition-form" onSubmit={submit} className="flex flex-wrap items-end gap-3">
        <label className="grid gap-1 text-sm">
          {t[RSC.RUNS_COMPOSITION_A_LABEL]}
          <Input data-testid="composition-a" value={draft.a} onChange={(event) => setDraft({ ...draft, a: event.target.value })} />
        </label>
        <label className="grid gap-1 text-sm">
          {t[RSC.RUNS_COMPOSITION_B_LABEL]}
          <Input data-testid="composition-b" value={draft.b} onChange={(event) => setDraft({ ...draft, b: event.target.value })} />
        </label>
        <Button type="submit" size="sm" disabled={invalid || draft.a.trim() === ""}>{t[RSC.RUNS_COMPOSITION_SHOW_BUTTON]}</Button>
      </form>
      <p className="text-sm text-muted">{t[RSC.RUNS_COMPOSITION_HINT_MESSAGE]}</p>
      {invalid && <p role="alert" className="text-sm text-danger">{t[RSC.RUNS_COMPOSITION_INVALID_ALERT]}</p>}
      {failed && <p role="alert" className="text-sm text-danger">{t[ROOT.COMMON_ERROR_ALERT]}</p>}
      {result}
    </div>
  );
}
