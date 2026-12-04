import type { RoutingCheck } from "dualcontext_domain/common";
import type { StoreContext } from "../store/context";
import { isTerminal } from "../store/model";
import { checkPollMs, pollFailureLimit } from "./store";

/**
 * 점검 하나가 끝날 때까지 checkPollMs 간격으로 다시 읽는다(개선 재측정처럼 화면의 「지금 점검」과 따로 도는 점검용).
 * alive() 가 false 가 되면(상점 dispose) 마지막으로 읽은 상태로 멈춘다. 연속 실패 pollFailureLimit 번이면 던진다.
 */
export async function waitForCheck(ctx: StoreContext, first: RoutingCheck, alive: () => boolean, onUpdate?: (check: RoutingCheck) => void): Promise<RoutingCheck> {
  let check = first;
  let failures = 0;
  while (!isTerminal(check.status) && alive()) {
    await new Promise<void>((resolve) => void ctx.timers.setTimeout(resolve, checkPollMs));
    if (!alive()) break;
    try {
      check = await ctx.api.getCheck(check.id);
      failures = 0;
      onUpdate?.(check);
    } catch (error) {
      if (++failures >= pollFailureLimit) throw error;
    }
  }
  return check;
}
