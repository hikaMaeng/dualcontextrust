import { CONTEXT_MODES, planModeText } from "../../../components/plan-labels";
import { Button } from "../../../components/ui/button";
import { Input, Select, Textarea } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { RSC as COMMON } from "../../../resource";
import { RSC as GAPS } from "../gap/resource";
import { RSC as MODES } from "../mode/resource";
import { RSC as PROMPTS } from "../prompts/resource";
import samples from "../../../../../assets/refined-prompts.json";
import { addPath, addVerifiedPath, editPath, pathNodes, validPath, validSwitches, variables, type Definition } from "./model";
import { pathSwitches, RSC } from "./resource";
import { RefinedExample } from "./refined-example";

type Props = { t: Texts; draft: Definition; onChange: (value: Definition) => void; useTemplate: (id: string, key: string) => void };

export function PathFields({ t, draft, onChange, useTemplate }: Props) {
  const labels = {
    writerPrompt: t[RSC.GRAPH_INLINE_LABEL],
    planPrompt: t[RSC.GRAPH_PLANNING_LABEL],
    selectPrompt: t[RSC.GRAPH_SELECT_LABEL],
    answerPrompt: t[RSC.GRAPH_ANSWER_LABEL],
    evaluatePrompt: t[PROMPTS.PLAN_PROMPTS_EVALUATE_LABEL]
  };
  const paths = pathNodes(draft);
  if (!paths.length) return <>
    <span className="text-muted">{t[RSC.GRAPH_DEFAULTWRITER_MESSAGE]}</span>
    <div className="flex flex-wrap gap-2">
      {(["classic", "reevaluate"] as const).map((mode) => {
        const label = t[mode === "classic" ? RSC.GRAPH_VERIFY_TEXT : RSC.GRAPH_VERIFY_EVAL_TEXT];
        return <Button key={mode} type="button" data-testid={"graph-add-" + mode} className="h-auto whitespace-normal py-2"
          onClick={() => onChange(addVerifiedPath(draft, label, mode, samples))}>
          {label}
        </Button>;
      })}
      <Button type="button" variant="outline" onClick={() => onChange(addPath(draft))}>
        {t[RSC.GRAPH_ADD_BUTTON]}
      </Button>
    </div>
    <span className="text-xs text-muted">{t[RSC.GRAPH_INLINE_MESSAGE]}</span>
  </>;
  return paths.map(([id, { body }]) => {
    const change = (key: string, value: string | boolean) => onChange(editPath(draft, id, key, value));
    const verified = body.writer === "verified";
    const requiresPrompt = (key: string) => verified &&
      (key === "writerPrompt" || (key === "evaluatePrompt" && body.mode === "reevaluate"));
    const skipPlanning = body.decompose === false || (body.decompose == null &&
      (body.mode === "classic" || (verified && body.mode === "reevaluate")));
    return (
      <fieldset key={id} className="grid min-w-0 gap-3 rounded-md border border-line p-3 text-sm">
        <legend className="px-1 font-mono text-muted">request / {id}</legend>
        <label className="grid gap-1">
          {t[RSC.GRAPH_HYPOTHESIS_LABEL]}
          <Input value={String(body.name ?? "")} required maxLength={96} onChange={(e) => change("name", e.target.value)} />
        </label>
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-4">
          <label className="grid gap-1">
            {t[MODES.PLAN_MODE_HEADING_TEXT]}
            <Select value={String(body.mode ?? "")} onChange={(e) => change("mode", e.target.value)}>
              <option value="">{t[RSC.GRAPH_INHERIT_TEXT]}</option>
              {CONTEXT_MODES.map((mode) => <option key={mode} value={mode}>{planModeText(mode, t)}</option>)}
            </Select>
          </label>
          <label className="grid gap-1">
            {t[COMMON.APP_NAV_WRITERS_BUTTON]}
            <Select value={String(body.writer ?? "")} onChange={(e) => change("writer", e.target.value)}>
              <option value="" disabled>—</option>
              <option value="verified">{t[RSC.GRAPH_VERIFY_TEXT]}</option>
              <option value="active">{t[RSC.GRAPH_ACTIVEWRITER_TEXT]}</option>
              <option value="citations">{t[RSC.GRAPH_CITATIONS_TEXT]}</option>
              <option value="request">{t[RSC.GRAPH_REQUESTWRITER_TEXT]}</option>
            </Select>
          </label>
          <label className="grid gap-1">
            {t[GAPS.PLAN_GAP_HEADING_TEXT]}
            <Select value={String(body.gapCheck ?? "")} onChange={(e) => change("gapCheck", e.target.value)}>
              <option value="">{t[RSC.GRAPH_INHERIT_TEXT]}</option>
              <option value="on">{t[GAPS.PLAN_GAP_ON_TEXT]}</option>
              <option value="shadow">{t[GAPS.PLAN_GAP_SHADOW_TEXT]}</option>
              <option value="off">{t[GAPS.PLAN_GAP_OFF_TEXT]}</option>
            </Select>
          </label>
          <label className="grid gap-1">
            {t[RSC.GRAPH_REASONING_LABEL]}
            <Select data-testid="graph-effort" value={String(body.reasoningEffort ?? "")} onChange={(e) => change("reasoningEffort", e.target.value)}>
              <option value="">{t[RSC.GRAPH_INHERIT_TEXT]}</option>
              {["none", "low", "medium", "high"].map((effort) => <option key={effort} value={effort}>{effort}</option>)}
            </Select>
          </label>
        </div>
        <div className="grid gap-3 lg:grid-cols-3">
          {pathSwitches.map(({ key, label, message, inherited }) => (
            <label className="grid content-start gap-1" key={key}>
              {t[label]}
              <Select data-testid={"graph-" + key} value={typeof body[key] === "boolean" ? String(body[key]) : ""}
                onChange={(e) => change(key, e.target.value === "" ? "" : e.target.value === "true")}>
                <option value="">{t[inherited]}</option>
                <option value="true">{t[GAPS.PLAN_GAP_ON_TEXT]}</option>
                <option value="false">{t[GAPS.PLAN_GAP_OFF_TEXT]}</option>
              </Select>
              <span className={(key === "decompose" && skipPlanning) || (key === "refined" && body.refined === true) ? "font-semibold" : "text-xs text-muted"}>
                {t[message]}
              </span>
            </label>
          ))}
        </div>
        {(Object.keys(variables) as Array<keyof typeof variables>).map((key) =>
          key === "writerPrompt" && !verified && body.writerPrompt == null ? null : (
          <div key={key} className="grid gap-1">
            <div className="flex flex-wrap items-center justify-between gap-1">
              <label htmlFor={id + "-" + key}>
                {labels[key]}
                <code className="ms-2 text-xs text-muted" dir="ltr">{variables[key].join(" ")}{key === "evaluatePrompt" && verified ? " {{items}}" : ""}</code>
              </label>
              <Button type="button" size="sm" variant="outline" disabled={Boolean(body[key])}
                onClick={() => {
                  if (key === "writerPrompt") change(key, samples.writer);
                  else if (key === "evaluatePrompt" && body.refined === true) change(key, samples.evaluate);
                  else useTemplate(id, key);
                }}>
                {t[RSC.GRAPH_TEMPLATE_BUTTON]}
              </Button>
            </div>
            {key === "evaluatePrompt" && <span className={body.mode && body.mode !== "reevaluate" ? "font-semibold" : "text-xs text-muted"}>
              {t[RSC.GRAPH_EVALMODE_MESSAGE]}
            </span>}
            {key === "writerPrompt" && <span className="text-xs text-muted">{t[RSC.GRAPH_INLINE_MESSAGE]}</span>}
            <Textarea id={id + "-" + key} value={String(body[key] ?? "")}
              required={requiresPrompt(key)}
              className={body[key] ? "min-h-40" : "min-h-12"} rows={1}
              placeholder={requiresPrompt(key) ? labels[key] : t[RSC.GRAPH_INHERIT_TEXT]} onChange={(e) => change(key, e.target.value)} />
            {key === "planPrompt" && <span className="text-xs text-muted">{t[RSC.GRAPH_PLANNING_MESSAGE]}</span>}
            {key === "evaluatePrompt" && <span className="text-xs text-muted">{t[RSC.GRAPH_NEEDS_MESSAGE]}</span>}
            {key === "evaluatePrompt" && body.refined === true && (body.mode === "reevaluate" || body[key] != null) && !String(body[key] ?? "").includes("{{items}}") && (
              <span className="text-xs font-semibold">{t[RSC.GRAPH_EVALUATE_MESSAGE]}</span>
            )}
            {key === "evaluatePrompt" && <RefinedExample step="evaluate" t={t}
              current={String(body[key] ?? "")} apply={(sample) => change(key, sample)} />}
          </div>
        ))}
        {!validPath(body) && <p className="text-danger">
          {!validSwitches(body)
            ? <>{t[RSC.GRAPH_INVALID_ALERT]} <code dir="ltr">decompose, procedure, refined (true / false)</code></>
            : verified || body.writerPrompt != null ? t[RSC.GRAPH_INLINE_ALERT] : t[RSC.GRAPH_INVALIDPATH_ALERT]}
        </p>}
      </fieldset>
    );
  });
}
