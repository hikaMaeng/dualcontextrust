import { useRef, useState } from "react";
import samples from "../../../../../assets/refined-prompts.json";
import { Button } from "../../../components/ui/button";
import type { Texts } from "../../../i18n";
import { RSC } from "./resource";

type Props = {
  t: Texts;
  current: string;
  apply: (sample: string) => void;
  step: "evaluate" | "writer";
};

const paths = {
  evaluate: "E · evaluate",
  writer: "W · LLM · batch"
};

export function RefinedExample(props: Props) {
  const { step, t, current, apply } = props;
  const source = useRef<HTMLPreElement>(null);
  const [status, setStatus] = useState("");
  const sample = samples[step];

  async function copy() {
    try {
      await navigator.clipboard.writeText(sample);
      setStatus(t[RSC.GRAPH_COPIED_STATUS]);
    } catch {
      if (source.current) window.getSelection()?.selectAllChildren(source.current);
      setStatus(t[RSC.GRAPH_MANUAL_MESSAGE]);
    }
  }

  return <details data-testid={"example-" + step} className="min-w-0 rounded border border-line p-2 text-xs">
    <summary className="cursor-pointer text-accent">{t[RSC.GRAPH_EXAMPLE_LABEL]} · {paths[step]}</summary>
    <p className="mt-2 text-muted">
      {t[step === "evaluate" ? RSC.GRAPH_EVALUATE_MESSAGE : RSC.GRAPH_WRITER_MESSAGE]}
    </p>
    <pre ref={source} className="my-2 max-h-56 overflow-auto whitespace-pre-wrap break-words rounded bg-canvas p-2" dir="ltr">{sample}</pre>
    <div className="flex flex-wrap items-center gap-2">
      <Button type="button" variant="outline" size="sm" onClick={() => void copy()}>{t[RSC.GRAPH_COPY_BUTTON]}</Button>
      <Button type="button" variant="outline" size="sm" disabled={current !== ""} onClick={() => apply(sample)}>
        {t[RSC.GRAPH_FILL_BUTTON]}
      </Button>
      {status && <span role="status">{status}</span>}
    </div>
  </details>;
}
