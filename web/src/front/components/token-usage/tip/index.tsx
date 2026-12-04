import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

const width = 440;

/**
 * 짧은 값(children)과 마우스오버 · 포커스 상세(lines). 상세는 body 에 고정 위치로 띄워 스크롤 · 말줄임 영역에 잘리지 않는다.
 * 링크 안에 둘 때는 focusable=false(링크 안에 포커스 대상을 겹치지 않는다).
 */
export function Tip({ lines, testId, focusable = true, className, data, children }: { lines: string[]; testId: string; focusable?: boolean; className?: string; data?: Record<`data-${string}`, string | number>; children: ReactNode }) {
  const id = useId();
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const tip = useRef<HTMLDivElement>(null);
  const open = (target: HTMLElement) => setAnchor(target.getBoundingClientRect());
  // 그린 뒤 실제 높이를 재어 값 아래에 두되, 창 아래로 넘치면 위로 밀어 올린다(상세가 잘리지 않게). 말풍선은 포인터를 받지 않아 값과 겹쳐도 된다.
  useLayoutEffect(() => {
    const box = tip.current;
    if (!anchor || !box) return;
    box.style.left = `${Math.max(8, Math.min(anchor.left, window.innerWidth - box.offsetWidth - 8))}px`;
    box.style.top = `${Math.max(8, Math.min(anchor.bottom + 6, window.innerHeight - box.offsetHeight - 8))}px`;
  }, [anchor, lines]);
  return (
    <span
      data-testid={testId}
      {...data}
      tabIndex={focusable ? 0 : undefined}
      aria-describedby={anchor ? id : undefined}
      onMouseEnter={(event) => open(event.currentTarget)}
      onMouseLeave={() => setAnchor(null)}
      onFocus={(event) => open(event.currentTarget)}
      onBlur={() => setAnchor(null)}
      onKeyDown={(event) => event.key === "Escape" && setAnchor(null)}
      className={className ?? "cursor-help whitespace-nowrap tabular-nums underline decoration-dotted underline-offset-4"}
    >
      {children}
      {anchor && lines.length > 0 &&
        createPortal(
          <div
            ref={tip}
            role="tooltip"
            id={id}
            data-testid="token-tip"
            style={{ position: "fixed", left: 8, top: 8, width, maxWidth: "calc(100vw - 16px)", maxHeight: "calc(100vh - 16px)" }}
            className="pointer-events-none z-50 overflow-hidden whitespace-pre-wrap break-words rounded-md border border-line bg-surface p-3 text-start text-xs leading-5 text-fg shadow-lg"
          >
            {lines.join("\n")}
          </div>,
          document.body
        )}
    </span>
  );
}
