import { share } from "../../../../../lib/changes";
import { useContext, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { RunNodeDetail } from "dualcontext_domain/common";
import { NodeVersions } from "../../../../../lib/run";
import { loadNode } from "../../../api";

/** idle 읽지 않음(키 없음), loading 읽는 중, ready 문서 있음, missing 문서 없음(404 · 문서를 남기지 않는 노드), failed 읽기 실패. */
export type NodeDocStatus = "idle" | "loading" | "ready" | "missing" | "failed";
export type NodeDoc = { status: NodeDocStatus; doc: RunNodeDetail | null };

export const hasNoDocument = (key: string): boolean => key === "query";

type Options = { running: boolean; stored: boolean; enabled?: boolean };
type Result = NodeDoc & { for: string };

export function useNodeDetail(runId: number, key: string | null, options: Options): NodeDoc {
  const last = useRef<Result>({ status: "idle", doc: null, for: "" });
  const [state, setState] = useState(last.current);
  const enabled = options.enabled !== false && key !== null && !hasNoDocument(key);
  const identity = `${runId}|${key}`;
  const versions = useContext(NodeVersions);
  const version = useSyncExternalStore(versions.subscribe, () => versions.version(key));
  const refresh = useRef<((running: boolean) => void) | null>(null);

  // Keep the current read alive when another version arrives for the same document.
  useEffect(() => {
    if (!enabled || key === null) return;
    const controller = new AbortController();
    let timer: number | undefined;
    let reading = false, pending = false, retry = false;
    const read = async () => {
      window.clearTimeout(timer);
      if (reading) { pending = true; return; }
      if (document.hidden) {
        document.addEventListener("visibilitychange", read, { once: true });
        return;
      }
      reading = true;
      const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]);
      let result: Result;
      try {
        const doc = await loadNode(runId, key, signal);
        signal.throwIfAborted();
        result = { status: doc ? "ready" : "missing", doc, for: identity };
      } catch {
        if (controller.signal.aborted) return;
        result = { status: "failed", doc: last.current.for === identity ? last.current.doc : null, for: identity };
      }
      reading = false;
      if (share(last.current, result) !== last.current) setState(last.current = result);
      if (pending) { pending = false; void read(); }
      else if (retry && result.status === "failed") timer = window.setTimeout(read, 6000);
    };
    refresh.current = running => { retry = running; void read(); };
    return () => {
      refresh.current = null;
      controller.abort();
      document.removeEventListener("visibilitychange", read);
      window.clearTimeout(timer);
    };
  }, [enabled, runId, key, identity]);

  useEffect(() => {
    refresh.current?.(options.running);
  }, [enabled, identity, options.stored, options.running, version]);

  if (!enabled) return { status: "idle", doc: null };
  if (state.for !== identity) return { status: "loading", doc: null };
  return state;
}
