import { observe, share } from "../../../../lib/changes";
import type { RoutingCheck } from "dualcontext_domain/common";
import type { StoreContext } from "../store/context";
import { isTerminal } from "../store/model";
import { pollFailureLimit } from "./store";

/** 개선 전후 점검은 사용자가 선택한 기록과 별도로 종료까지 추적한다. */
export async function waitForCheck(ctx: StoreContext, first: RoutingCheck, cancel: AbortSignal, onUpdate: (check: RoutingCheck) => void): Promise<RoutingCheck> {
  if (isTerminal(first.status)) return first;
  cancel.throwIfAborted();
  return new Promise((resolve, reject) => {
    let failures = 0, latest = first;
    const finish = () => {
      watch.stop();
      cancel.removeEventListener("abort", abort);
    };
    const abort = () => { finish(); reject(cancel.reason); };
    const watch = observe(`checks:${first.id}`, async signal => {
      const next = await ctx.api.getCheck(first.id, signal);
      signal.throwIfAborted();
      failures = 0;
      if (share(latest, next) !== latest) onUpdate(latest = next);
      if (isTerminal(next.status)) { finish(); resolve(next); }
    }, { onError(error) {
      if (++failures >= pollFailureLimit) { finish(); reject(error); }
    } });
    cancel.addEventListener("abort", abort, { once: true });
  });
}
