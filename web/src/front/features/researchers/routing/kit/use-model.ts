import { useSyncExternalStore } from "react";
import type { Emitter } from "./emitter";

/**
 * 모델(또는 하위 모델)을 구독하고 살아 있는 인스턴스를 돌려준다. 렌더에서 읽는 모든 조각을 구독해야 한다(찢김 방지 계약).
 */
export function useModel<T extends Emitter>(model: T): T {
  useSyncExternalStore(model.subscribe, model.getVersion, model.getVersion);
  return model;
}
