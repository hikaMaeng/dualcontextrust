import type { ReactNode } from "react";

type Props = {
  /** 제목 요소 id 의 앞부분(카드마다 고유). */
  id: string;
  /** 카드 번호(1~5). 화면 흐름의 순서 표시. */
  step?: number;
  title: string;
  description: string;
  /** 우상단(출처 전환 탭 같은 것). */
  actions?: ReactNode;
  testId: string;
  children: ReactNode;
};

/**
 * 데이터셋 카드 틀(Unsloth Studio 의 데이터셋 카드 감각): 어두운 면, 왼쪽 위 제목 + 설명, 오른쪽 위 동작.
 * 접근 가능한 이름은 제목(aria-labelledby)이다. 글자는 부르는 쪽이 리소스 키로 넘긴다.
 */
export function DatasetCard({ id, step, title, description, actions, testId, children }: Props) {
  return (
    <section aria-labelledby={`${id}-title`} data-testid={testId} className="grid min-w-0 gap-4 rounded-lg border border-line bg-surface p-4">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="grid min-w-0 gap-1">
          <h3 id={`${id}-title`} className="flex items-center gap-2 text-base font-semibold">
            {step !== undefined && (
              <span aria-hidden="true" className="inline-flex h-6 w-6 items-center justify-center rounded-full border border-line text-xs text-muted">
                {step}
              </span>
            )}
            {title}
          </h3>
          <p className="max-w-3xl text-sm text-muted">{description}</p>
        </div>
        {actions}
      </header>
      {children}
    </section>
  );
}
