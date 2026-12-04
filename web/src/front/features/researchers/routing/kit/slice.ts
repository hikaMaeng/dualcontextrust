// 한 값을 가진 하위 모델(react-model-render 의 SliceModel). 자기 Emitter 를 가져 구독한 컴포넌트만 다시 그린다.
import { Emitter } from "./emitter";

export type ModelUpdate<T> = T | ((current: T) => T);

export class SliceModel<T> extends Emitter {
  constructor(public value: T) {
    super();
  }

  /** 값을 바꾼다. Object.is 로 같으면 emit 하지 않는다. */
  set(update: ModelUpdate<T>): void {
    const next = typeof update === "function" ? (update as (current: T) => T)(this.value) : update;
    if (Object.is(next, this.value)) return;
    this.value = next;
    this.emit();
  }

  /** 값을 제자리에서 고친 뒤 emit 한다. */
  mutate(update: (current: T) => void): void {
    update(this.value);
    this.emit();
  }
}
