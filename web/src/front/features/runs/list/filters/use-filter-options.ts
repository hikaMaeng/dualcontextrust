import { observe, share } from "../../../../lib/changes";
import { useEffect, useState } from "react";
import { loadFilterOptions } from "../../api";
import type { RunFilterOptions } from "../../api/types";

const none: RunFilterOptions = { researchers: [], procedures: [] };

export function useFilterOptions() {
  const [options, setOptions] = useState(none);
  useEffect(() => {
    let current = none;
    return observe("runs", async (signal) => {
      const loaded = await loadFilterOptions(signal);
      signal.throwIfAborted();
      if (share(current, loaded) !== current) setOptions(current = loaded);
    }, { fallback: () => false, onError: () => {} }).stop;
  }, []);
  return { options };
}
