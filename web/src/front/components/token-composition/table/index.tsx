import type { ReactNode } from "react";

export type Row = {
  key: string;
  /** 첫 칸은 줄 머리글이다. */
  cells: ReactNode[];
  data?: Record<`data-${string}`, string | number>;
};

/** 제목(caption)과 열 머리글이 있는 표 하나. 숫자 열은 오른쪽 정렬. 좁으면 표만 가로로 스크롤한다. */
export function Table({ caption, head, rows, testId, rowTestId }: { caption: string; head: string[]; rows: Row[]; testId: string; rowTestId: string }) {
  return (
    <div className="overflow-x-auto">
      <table data-testid={testId} className="w-full border-collapse text-sm">
        <caption className="pb-1 pt-2 text-start font-semibold">{caption}</caption>
        <thead>
          <tr className="border-b border-line text-muted">
            {head.map((label, index) => (
              <th key={label + index} scope="col" className={`px-2 py-1 font-normal ${index === 0 ? "text-start" : "text-end"}`}>{label}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.key} data-testid={rowTestId} data-key={row.key} {...row.data} className="border-b border-line">
              {row.cells.map((cell, index) =>
                index === 0 ? (
                  <th key={index} scope="row" className="px-2 py-1 text-start font-normal">{cell}</th>
                ) : (
                  <td key={index} className="whitespace-nowrap px-2 py-1 text-end tabular-nums">{cell}</td>
                )
              )}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** 비중 막대와 수. 막대는 장식이고 값은 글자로 읽힌다. */
export function Share({ share, text }: { share: number; text: string }) {
  return (
    <span className="inline-flex items-center justify-end gap-2">
      <span aria-hidden="true" className="inline-block h-2 w-24 overflow-hidden rounded-sm bg-surface">
        <span className="block h-full bg-accent" style={{ width: `${Math.min(100, share * 100)}%` }} />
      </span>
      <span>{text}</span>
    </span>
  );
}
