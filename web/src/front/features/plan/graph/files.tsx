import { useState } from "react";
import { Button } from "../../../components/ui/button";
import { Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { settings } from "./api";
import { factorial, type Factorial } from "./factorial";
import { FactorialResults } from "./factorial-view";
import type { Definition } from "./model";
import { comparison, differences, experiment, type Comparison, type Experiment } from "./pilot";
import { RSC } from "./resource";

function Results({ report, t }: { report: Comparison; t: Texts }) {
  return (
    <div className="min-w-0 overflow-auto text-sm" data-testid="graph-report">
      <p>{t[RSC.GRAPH_REPORT_MESSAGE]}</p>
      {!report.complete && <p role="alert" className="text-danger">{t[RSC.GRAPH_INCOMPLETE_ALERT]}</p>}
      <table className="mt-2 w-full text-start text-xs tabular-nums" dir="ltr">
        <thead>
          <tr className="text-muted">
            <th className="text-start">{t[RSC.GRAPH_FAMILY_LABEL]}</th>
            <th>{t[RSC.GRAPH_PAIRED_LABEL]}</th>
            <th>{t[RSC.GRAPH_METRIC_LABEL]}</th>
            <th>{report.baseline}</th>
            <th>{report.candidate}</th>
            <th>✗ → ✓</th>
            <th>✓ → ✗</th>
          </tr>
        </thead>
        <tbody>
          {Object.entries({ overall: report.overall, ...report.families }).flatMap(([label, row]) =>
            (["context", "answer"] as const).map((metric, i) => (
              <tr key={label + metric} className={"text-center " + (!i ? "border-t border-line" : "")}>
                {i === 0 && <>
                  <th rowSpan={2} scope="rowgroup" className="py-2 text-start">{label}</th>
                  <td rowSpan={2}>{row.paired}/{row.planned}</td>
                </>}
                <td>{metric}</td>
                <td>{row[metric].baseline_pass}</td>
                <td>{row[metric].candidate_pass}</td>
                <td>{row[metric].wrong_to_right}</td>
                <td>{row[metric].right_to_wrong}</td>
              </tr>
            )))}
        </tbody>
      </table>
    </div>
  );
}

type Props = { t: Texts; draft: Definition | null; onImport: (definition: Definition) => void };

export function PilotFiles({ t, draft, onImport }: Props) {
  const [spec, setSpec] = useState<Experiment | null>(null);
  const [report, setReport] = useState<Comparison | null>(null);
  const [factorialReport, setFactorialReport] = useState<Factorial | null>(null);
  const [choice, setChoice] = useState(0);
  const [diff, setDiff] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);

  async function read(file: File) {
    setLoading(true);
    setError("");
    setReport(null);
    setFactorialReport(null);
    setSpec(null);
    setDiff([]);
    try {
      if (file.size > 16 * 1024 * 1024) throw new Error();
      const data: unknown = JSON.parse(await file.text());
      if (factorial(data)) {
        setFactorialReport(data);
        return;
      }
      if (comparison(data)) {
        setReport(data);
        return;
      }
      const pilot = experiment(data);
      if (!pilot) throw new Error();
      setChoice(0);
      if (pilot.config) {
        try { setDiff(differences(pilot.config, (await settings()).config)); }
        catch { setError(t[RSC.GRAPH_SETTINGS_ALERT]); }
      }
      setSpec(pilot);
    } catch {
      setError(t[RSC.GRAPH_FILE_ALERT]);
    } finally {
      setLoading(false);
    }
  }

  function download() {
    const href = URL.createObjectURL(new Blob([JSON.stringify(draft, null, 2)], { type: "application/json" }));
    const link = document.createElement("a");
    link.href = href;
    link.download = "graph.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(href), 1000);
  }

  return (
    <details className="min-w-0">
      <summary className="cursor-pointer">{t[RSC.GRAPH_FILES_LABEL]}</summary>
      <div className="mt-2 grid min-w-0 gap-2 rounded border border-line p-3">
        <div className="flex flex-wrap items-end gap-3">
          <label className="grid min-w-0 gap-1 break-words text-xs text-muted">
            pilot.json · manifest.json · graph.json · report.json · factorial_report.json
            <input type="file" className="min-w-0 file:me-2 file:cursor-pointer file:rounded file:border file:border-line file:p-2 file:text-fg"
              data-testid="graph-file" accept=".json,application/json" disabled={loading}
              onChange={(e) => { const file = e.target.files?.[0]; if (file) void read(file); }} />
          </label>
          <Button type="button" size="sm" variant="outline" disabled={!draft || !Object.values(draft).some(Boolean)} onClick={download}>
            {t[RSC.GRAPH_DOWNLOAD_BUTTON]}
          </Button>
        </div>
        {error && <p role="alert" className="text-danger">{error}</p>}
        {spec && <>
          <p className="text-muted">{t[RSC.GRAPH_IMPORT_MESSAGE]}</p>
          {diff.length > 0 && <p role="alert" className="break-words text-danger">{t[RSC.GRAPH_DIFFERENT_ALERT]} · {diff.join(", ")}</p>}
          <div className="flex flex-wrap items-center gap-2">
            <Select aria-label={t[RSC.GRAPH_HYPOTHESIS_LABEL]} className="w-auto max-w-full" value={choice} onChange={(e) => setChoice(Number(e.target.value))}>
              {spec.arms.map(([name], i) => <option key={name} value={i}>{name}</option>)}
            </Select>
            <Button type="button" size="sm" variant="outline" onClick={() => onImport(spec.arms[choice][1])}>
              {t[RSC.GRAPH_IMPORT_BUTTON]}
            </Button>
          </div>
        </>}
        {report && <Results t={t} report={report} />}
        {factorialReport && <FactorialResults key={factorialReport.manifest_id} t={t} report={factorialReport} />}
      </div>
    </details>
  );
}
