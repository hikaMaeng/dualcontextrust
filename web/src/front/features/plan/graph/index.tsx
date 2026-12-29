import { subscribeHash } from "../../../lib/hash";
import { memo, useEffect, useMemo, useRef, useSyncExternalStore, useState } from "react";
import { Button } from "../../../components/ui/button";
import { Textarea } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { RSC as COMMON } from "../../../resource";
import { RSC as PAGER } from "../../runs/list/pager/resource";
import { validationMessage } from "../api";
import { RSC as PROMPTS } from "../prompts/resource";
import * as graph from "./api";
import { PathFields } from "./fields";
import { PilotFiles } from "./files";
import { editPath, invalidPlacement, parseDraft, publishable, type Pointer, type Publication, type Revision } from "./model";
import { RSC } from "./resource";

const format = (value: Publication | null) => JSON.stringify(value?.definition ?? {}, null, 2);
const label = (revision: string | null, t: Texts) => revision ?? t[RSC.GRAPH_DEFAULT_TEXT];

const CompiledPlan = memo(function CompiledPlan({ graph, t }: { graph: Publication; t: Texts }) {
  return (
    <details className="min-w-0">
      <summary className="cursor-pointer break-all">{t[RSC.GRAPH_COMPILED_LABEL]} · {graph.revision}</summary>
      <div className="mt-2 max-h-72 overflow-auto rounded-md border border-line p-2" dir="ltr">
        <table className="w-full text-left font-mono text-xs">
          <tbody>
            {Object.entries(graph.plan.nodes).map(([id, node]) => (
              <tr key={id} className="border-b border-line last:border-0">
                <th scope="row" className="p-1">{graph.plan.entries.includes(id) && "▶ "}{id}</th>
                <td className="p-1 text-muted">{node.body.implementation}</td>
                <td className="p-1">→ {node.targets.join(", ") || "∎"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
});

export const GraphEditor = memo(function GraphEditor({ t }: { t: Texts }) {
  const [state, setState] = useState<Pointer | null>(null);
  const [selected, setSelected] = useState<Publication | null>(null);
  const [revisions, setRevisions] = useState<Revision[]>([]);
  const [offset, setOffset] = useState(0);
  const [text, setText] = useState("{}");
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const generation = useRef(0);
  const draft = useMemo(() => parseDraft(text), [text]);
  const dirty = text !== useMemo(() => format(selected), [selected]);
  const canPublish = dirty && draft && publishable(draft);
  const discard = () => !dirty || window.confirm(t[RSC.GRAPH_DISCARD_MESSAGE]);

  function select(next: Publication | null) {
    setSelected(next);
    setText(format(next));
  }

  function fail(e: unknown) {
    const conflict = e instanceof Error && e.message.startsWith("409 ");
    setError(conflict ? t[RSC.GRAPH_CONFLICT_ALERT] : validationMessage(e) ?? t[COMMON.COMMON_ERROR_ALERT]);
  }

  async function execute(task: (valid: () => boolean) => Promise<void>) {
    const token = ++generation.current;
    const valid = () => token === generation.current;
    setError("");
    setBusy(true);
    setSaved(false);
    try { await task(valid); }
    catch (e) { if (valid()) fail(e); }
    finally { if (valid()) setBusy(false); }
  }

  async function page(next: number) {
    const token = generation.current;
    const rows = await graph.history(next);
    if (token !== generation.current) return;
    setRevisions(rows);
    setOffset(next);
  }

  async function reload(valid: () => boolean, revision?: string) {
    const [pointer, revisions] = await Promise.all([graph.pointer(), graph.history(0)]);
    if (!valid()) return;
    const choice = revision ?? pointer.activeRevision;
    const loaded = choice ? await graph.loadRevision(choice) : null;
    if (!valid()) return;
    setState(pointer);
    setRevisions(revisions);
    setOffset(0);
    select(loaded);
  }

  const requested = useSyncExternalStore(subscribeHash, () =>
    /^#plan\/graph\/([a-f0-9]{64})$/.exec(window.location.hash)?.[1]);
  const previous = useRef(requested);
  const restoring = useRef(false);
  useEffect(() => {
    if (restoring.current && previous.current === requested) { restoring.current = false; return; }
    if (previous.current !== requested && !discard()) {
      restoring.current = true;
      window.location.replace(previous.current ? `#plan/graph/${previous.current}` : "#plan");
      return;
    }
    previous.current = requested;
    void execute(valid => reload(valid, requested));
    return () => { generation.current++; };
  }, [requested]);

  function apply(kind: "publish" | "activate" | "default") {
    if (!state || busy || (kind !== "publish" && dirty)) return;
    const target = kind === "default" ? null : selected;
    const summary = kind === "publish" ? t[RSC.GRAPH_PUBLISH_BUTTON] : label(target?.revision ?? null, t);
    if (!window.confirm(t[RSC.GRAPH_CONFIRM_MESSAGE] + "\n" + summary)) return;
    void execute(async valid => {
      if (kind === "publish") {
        if (!canPublish || !draft) return;
        const result = await graph.publish(state.generation, draft);
        if (!valid()) return;
        setState(result.pointer);
        select(result.graph);
      } else {
        const pointer = await graph.activate(state.generation, target?.revision ?? null);
        if (!valid()) return;
        setState(pointer);
        select(target);
      }
      setSaved(true);
      await page(0);
    });
  }

  return (
    <details data-testid="graph-editor" open={Boolean(requested)} className="min-w-0 rounded-lg border border-line bg-surface p-4 text-sm">
      <summary className="cursor-pointer text-base font-semibold">
        {t[RSC.GRAPH_TITLE_TEXT]}
        {state && <span className="ms-3 font-mono text-xs font-normal text-muted">{state.activeRevision?.slice(0, 12) ?? t[RSC.GRAPH_DEFAULT_TEXT]} · g{state.generation}</span>}
      </summary>
      <fieldset disabled={busy} className="mt-3 grid min-w-0 gap-3">
        <p className="max-w-3xl text-muted">{t[RSC.GRAPH_HINT_MESSAGE]}</p>
        <nav aria-label={t[RSC.GRAPH_TITLE_TEXT]} className="flex flex-wrap gap-4 text-accent underline underline-offset-4">
          <a href="#router" target="_blank" rel="noreferrer">{t[COMMON.APP_NAV_ROUTER_BUTTON]}</a>
          <a href="#procedures" target="_blank" rel="noreferrer">{t[COMMON.APP_NAV_PROCEDURES_BUTTON]}</a>
          <a href="#writers" target="_blank" rel="noreferrer">{t[COMMON.APP_NAV_WRITERS_BUTTON]}</a>
          <button type="button" className="underline" onClick={() => document.getElementById("plan-prompts-heading")?.scrollIntoView()}>
            {t[PROMPTS.PLAN_PROMPTS_HEADING_TEXT]}
          </button>
        </nav>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => { if (discard()) void execute(reload); }}>
            {t[RSC.GRAPH_RELOAD_BUTTON]}
          </Button>
          {state && <span className="min-w-0 break-all text-xs">{t[RSC.GRAPH_ACTIVE_LABEL]} · {label(state.activeRevision, t)}</span>}
        </div>
        {state && <>
          <PilotFiles t={t} draft={draft} onImport={(value) => {
            if (!discard()) return;
            setSaved(false);
            setText(JSON.stringify(value, null, 2));
          }} />
          <details>
            <summary className="cursor-pointer">{t[RSC.GRAPH_HISTORY_LABEL]}</summary>
            <ul className="my-2 grid max-h-52 gap-1 overflow-auto">
              {revisions.map(({ revision, createdAt }) => (
                <li key={revision} className="min-w-0">
                  <Button type="button" size="sm" variant="ghost" className="h-auto w-full flex-wrap py-2"
                    aria-current={selected?.revision === revision ? "true" : undefined}
                    onClick={() => { if (discard()) void execute(async valid => { const result = await graph.loadRevision(revision); if (valid()) select(result); }); }}>
                    <time>{createdAt}</time>
                    <code className="break-all text-xs">{revision}</code>
                    {revision === state.activeRevision && t[RSC.GRAPH_ACTIVE_LABEL]}
                  </Button>
                </li>
              ))}
              {!revisions.length && <li className="text-muted">{t[COMMON.COMMON_EMPTY_MESSAGE]}</li>}
            </ul>
            <div className="flex gap-2">
              <Button type="button" size="sm" variant="outline" disabled={!offset} onClick={() => void execute(() => page(offset - graph.PAGE))}>{t[PAGER.RUNS_PAGER_PREV_BUTTON]}</Button>
              <Button type="button" size="sm" variant="outline" disabled={revisions.length < graph.PAGE} onClick={() => void execute(() => page(offset + graph.PAGE))}>{t[PAGER.RUNS_PAGER_NEXT_BUTTON]}</Button>
            </div>
          </details>
          {selected && <CompiledPlan graph={selected} t={t} />}
          {draft && !invalidPlacement(draft) && <PathFields t={t} draft={draft}
            onChange={(value) => { setSaved(false); setText(JSON.stringify(value, null, 2)); }}
            useTemplate={(id, key) => void execute(async valid => {
              const template = (await graph.prompts())[key];
              if (!valid()) return;
              if (!template) throw new Error("Missing template");
              setText(JSON.stringify(editPath(draft, id, key, template), null, 2));
            })} />}
          <label className="grid gap-1">
            <span>{t[RSC.GRAPH_DEFINITION_LABEL]} {dirty && " *"}</span>
            <Textarea dir="ltr" data-testid="graph-json" className="min-h-52 text-xs" spellCheck={false} value={text}
              onChange={(e) => { setSaved(false); setText(e.target.value); }} />
          </label>
          {!draft && <p role="alert" className="text-danger">{t[RSC.GRAPH_INVALID_ALERT]}</p>}
          {draft && invalidPlacement(draft) && <p role="alert" className="text-danger">{t[RSC.GRAPH_PLACEMENT_ALERT]}</p>}
          <div className="flex flex-wrap gap-2">
            <Button type="button" data-testid="graph-publish" disabled={!canPublish} onClick={() => apply("publish")}>{t[RSC.GRAPH_PUBLISH_BUTTON]}</Button>
            <Button type="button" variant="outline" disabled={dirty || !selected || selected.revision === state.activeRevision} onClick={() => apply("activate")}>{t[RSC.GRAPH_ACTIVATE_BUTTON]}</Button>
            <Button type="button" variant="outline" disabled={dirty || !state.activeRevision} onClick={() => apply("default")}>{t[RSC.GRAPH_DEFAULT_BUTTON]}</Button>
          </div>
        </>}
        {saved && <p role="status" className="text-muted">{t[COMMON.COMMON_SAVED_STATUS]}</p>}
        {error && <p role="alert" className="break-words text-danger">{error}</p>}
      </fieldset>
    </details>
  );
});
