import { useRef, type KeyboardEvent } from "react";
import { cn } from "../../../lib/utils";

type Props<T extends string> = {
  /** 탭 목록의 접근 가능한 이름. */
  label: string;
  /** id 앞부분: 탭 `${idPrefix}-tab-${id}`, 패널 `${idPrefix}-panel-${id}`. */
  idPrefix: string;
  items: { id: T; label: string }[];
  value: T;
  onChange: (id: T) => void;
};

/**
 * 작은 분절 탭(카드 우상단 출처 전환 · 하위 전환). role=tablist/tab 과 화살표 키 이동을 갖는다.
 * 패널은 부르는 쪽이 `role="tabpanel"` 과 `aria-labelledby={`${idPrefix}-tab-${value}`}` 로 그린다.
 */
export function SegmentedTabs<T extends string>({ label, idPrefix, items, value, onChange }: Props<T>) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const move = (event: KeyboardEvent, index: number) => {
    const delta = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (delta === 0) return;
    event.preventDefault();
    const next = (index + delta + items.length) % items.length;
    onChange(items[next].id);
    refs.current[next]?.focus();
  };
  return (
    <div role="tablist" aria-label={label} className="inline-flex flex-wrap gap-1 rounded-md border border-line bg-canvas p-1">
      {items.map((item, index) => (
        <button
          key={item.id}
          ref={(element) => {
            refs.current[index] = element;
          }}
          type="button"
          role="tab"
          id={`${idPrefix}-tab-${item.id}`}
          aria-selected={value === item.id}
          aria-controls={`${idPrefix}-panel-${item.id}`}
          tabIndex={value === item.id ? 0 : -1}
          onKeyDown={(event) => move(event, index)}
          onClick={() => onChange(item.id)}
          className={cn(
            "rounded px-3 py-1 text-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
            value === item.id ? "bg-surface text-fg" : "text-muted hover:text-fg"
          )}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
