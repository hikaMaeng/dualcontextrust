import { observe, share } from "../../../lib/changes";
import { useEffect, useRef, useState } from "react";
import { listRuns } from "../api";
import type { RunListPage } from "../api/types";
import type { ListQuery } from "../query";

export function useRunList(query: ListQuery) {
  const last = useRef<RunListPage | null>(null);
  const [state, setState] = useState({ data: last.current, query, failed: false, loading: true });

  useEffect(() => {
    let first = true;
    return observe("runs", async (signal) => {
      const page = await listRuns(query, signal);
      signal.throwIfAborted();
      const previous = last.current;
      if (previous) {
        const rows = new Map(previous.items.map(item => [item.id, item]));
        page.items = page.items.map(item => {
          const old = rows.get(item.id);
          if (!old) return item;
          if (old.status === "running" && item.status === "running") item.durationMs = old.durationMs;
          return share(old, item);
        });
        if (!first && previous.total === page.total && previous.pageSize === page.pageSize &&
            previous.items.length === page.items.length && page.items.every((row, i) => row === previous.items[i])) return;
      }
      first = false;
      last.current = page;
      setState({ data: page, query, failed: false, loading: false });
    }, {
      fallback: () => Boolean(last.current?.items.some(row => row.status === "running")),
      onError: () => {
        first = true;
        setState(old => old.failed && old.query === query ? old : { ...old, query, failed: true, loading: false });
      },
    }).stop;
  }, [query]);

  return { ...state, loading: state.loading || state.query !== query };
}
