import { useState } from "react";
import { Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { RSC as COMMON } from "../../../resource";
import { RSC as CANVAS } from "../../runs/view/workbench/canvas/resource";
import { RSC as REEVAL } from "../reevaluate/resource";
import { arms, combinations, factors, metrics, points, type Factorial, type FactorialSummary } from "./factorial";
import { RSC } from "./resource";

function Tables({ data, t }: { data: FactorialSummary; t: Texts }) {
  const headings = metrics.map((metric) => <th key={metric} scope="col" className="py-2 md:w-1/3">
    {t[metric === "context" ? CANVAS.RUNS_CANVAS_KIND_ITEM_TEXT : CANVAS.RUNS_CANVAS_KIND_ANSWER_TEXT]}
  </th>);
  const sections = {
    standalone: t[RSC.GRAPH_STANDALONE_LABEL],
    effects: t[RSC.GRAPH_EFFECTS_LABEL],
    interactions: t[RSC.GRAPH_INTERACTIONS_LABEL]
  };
  return <>
    <p className="text-muted">{t[RSC.GRAPH_BASELINE_MESSAGE]}</p>
    <div className="min-w-0 overflow-auto">
      <table dir="ltr" data-testid="factorial-arms" className="w-full text-center text-xs tabular-nums">
        <thead><tr className="text-muted">
          <th scope="col" className="text-start">P W D E</th>
          {headings}
        </tr></thead>
        <tbody>
          {arms.map((arm, index) => (
            <tr key={arm} className={"border-t border-line " + (index ? "" : "bg-surface font-semibold")}>
              <th scope="row" className="py-1.5 text-start font-mono">
                {arm} <span className="ms-2 text-muted">{factors.filter((f) => arm.includes(f + "1")).join("+").toUpperCase() || "—"}</span>
              </th>
              {metrics.map((metric) => {
                const score = data.arms[arm][metric];
                return <td key={metric}>{score.passed}/{data.n} <span className="text-muted">({(100 * score.rate).toFixed(1)}%)</span></td>;
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
    <p className="mt-2 text-muted">{t[RSC.GRAPH_INTERVAL_MESSAGE]}</p>
    {(["standalone", "effects", "interactions"] as const).map((section) => (
      <div key={section} className="min-w-0 overflow-auto">
        <table dir="ltr" data-testid={"factorial-" + section} className="w-full text-center text-xs tabular-nums">
          <caption dir="auto" className="text-start text-sm font-semibold">{sections[section]}</caption>
          <thead><tr className="text-muted">
            <th scope="col" className="whitespace-nowrap text-start">Δ (%p)</th>
            {headings}
          </tr></thead>
          <tbody>
            {(section === "interactions" ? combinations : factors).map((key) => (
              <tr key={key} className="border-t border-line">
                <th scope="row" className="py-2 text-start">{key.toUpperCase().split("").join(" × ")}</th>
                {metrics.map((metric) => {
                  const score = data[section][key][metric];
                  return <td key={metric} className="py-1">
                    <strong>{points(score.delta)}</strong>{" "}
                    <span className="inline-block whitespace-nowrap text-muted">[{score.ci95.map(points).join(", ")}]</span>
                  </td>;
                })}
              </tr>
            ))}
          </tbody>
        </table>
        {section === "interactions" && <p className="mt-1 text-muted">{t[RSC.GRAPH_INTERACTION_MESSAGE]}</p>}
      </div>
    ))}
  </>;
}

export function FactorialResults({ report, t }: { report: Factorial; t: Texts }) {
  const [choice, setChoice] = useState("");
  const data = choice ? report.families[choice] : report.overall;
  return <section className="grid min-w-0 gap-2 text-sm" data-testid="factorial-report">
    <h3 className="font-semibold">{t[RSC.GRAPH_FACTORIAL_LABEL]} · {report.valid_runs}/{report.planned_runs}</h3>
    <code className="break-all text-xs text-muted">manifest_id · {report.manifest_id}</code>
    <ul className="flex flex-wrap gap-x-4 gap-y-1">
      <li><b>P</b> {t[RSC.GRAPH_PROCEDURE_LABEL]}</li>
      <li><b>W</b> {t[COMMON.APP_NAV_WRITERS_BUTTON]}</li>
      <li><b>D</b> {t[RSC.GRAPH_DECOMPOSE_LABEL]}</li>
      <li><b>E</b> {t[REEVAL.PLAN_REEVAL_HEADING_TEXT]}</li>
    </ul>
    {!report.complete || !data
      ? <p role="alert" className="text-danger">{t[RSC.GRAPH_INCOMPLETE_ALERT]}</p>
      : <>
        <label className="flex flex-wrap items-center gap-2">
          {t[RSC.GRAPH_FAMILY_LABEL]}
          <Select className="w-auto max-w-full" value={choice} onChange={(event) => setChoice(event.target.value)}>
            <option value="">{t[RSC.GRAPH_OVERALL_LABEL]}</option>
            {Object.entries(report.families).map(([name, item]) => <option key={name} value={name}>{name} ({item.n})</option>)}
          </Select>
        </label>
        <Tables t={t} data={data} />
      </>}
  </section>;
}
