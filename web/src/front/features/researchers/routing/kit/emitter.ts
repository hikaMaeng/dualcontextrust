// 렌더 트리거(react-model-render 의 Emitter 를 그대로 옮김). 모델은 자기 필드를 제자리에서 바꾸고 emit() 을 부른다.
// React 는 getVersion 만 스냅샷으로 읽고 데이터는 렌더 중 살아 있는 모델에서 읽는다.
// 원래 자리는 packages/dualcontext_domain/src/front/model 이지만 도메인 패키지는 이 작업의 범위 밖이라 라우팅 카드 안에 둔다.

export type Unsubscribe = () => void;

export class Emitter {
  #version = 0;
  #listeners = new Set<() => void>();

  /** useSyncExternalStore 의 subscribe. 구독 해제 함수를 돌려준다. */
  readonly subscribe = (onChange: () => void): Unsubscribe => {
    this.#listeners.add(onChange);
    return () => {
      this.#listeners.delete(onChange);
    };
  };

  /** useSyncExternalStore 의 getSnapshot. 데이터가 아니라 단조 증가 트리거다. */
  readonly getVersion = (): number => this.#version;

  /** 변경할 때마다 한 번 부른다. */
  protected emit(): void {
    this.#version++;
    for (const fn of this.#listeners) fn();
  }
}
