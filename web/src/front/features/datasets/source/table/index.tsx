import { useEffect, useState } from "react";
import type { DatasetTableInfo, TableSource } from "dualcontext_domain/common";
import { Field } from "../../../../components/layout";
import { Select } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { datasetsApi } from "../../client";
import { ApiErrorAlert } from "../../errors";
import { RSC } from "./resource";

type Props = {
  source: TableSource | null;
  /** 테이블을 고르면 차원(원본 · MRL)도 함께 초안에 넣는다. */
  onSelect: (info: DatasetTableInfo) => void;
  t: Texts;
};

/** 기존 테이블 출처: 고정 컬럼 형태의 테이블 목록에서 고른다. 차원은 DB 값이고 모델만 임베딩 카드에서 선언한다. */
export function TableSourcePanel({ source, onSelect, t }: Props) {
  const [tables, setTables] = useState<{ status: "loading" | "ready" | "failed"; items: DatasetTableInfo[]; error?: unknown }>({ status: "loading", items: [] });

  useEffect(() => {
    let live = true;
    datasetsApi
      .tables()
      .then((items) => live && setTables({ status: "ready", items }))
      .catch((error: unknown) => live && setTables({ status: "failed", items: [], error }));
    return () => {
      live = false;
    };
  }, []);

  const chosen = tables.items.find((item) => item.table === source?.table) ?? null;

  return (
    <div className="grid gap-3 md:grid-cols-2">
      <div className="grid content-start gap-2">
        {tables.status === "loading" && <p role="status" className="text-sm text-muted">{t[RSC.DATASETS_TABLE_LOADING_STATUS]}</p>}
        {tables.status === "failed" && <ApiErrorAlert error={tables.error} fallback={t[RSC.DATASETS_TABLE_FAILED_ALERT]} t={t} />}
        {tables.status === "ready" && tables.items.length === 0 && <p className="text-sm text-muted">{t[RSC.DATASETS_TABLE_EMPTY_MESSAGE]}</p>}
        <Field label={t[RSC.DATASETS_TABLE_SELECT_LABEL]}>
          <Select
            data-testid="dataset-table-select"
            value={source?.table ?? ""}
            onChange={(event) => {
              const info = tables.items.find((item) => item.table === event.target.value);
              if (info !== undefined) onSelect(info);
            }}
          >
            <option value="">{t[RSC.DATASETS_TABLE_NONE_TEXT]}</option>
            {tables.items.map((item) => <option key={item.table} value={item.table}>{item.table}</option>)}
            {source !== null && source.table !== "" && chosen === null && <option value={source.table}>{source.table}</option>}
          </Select>
        </Field>
        <p className="text-xs text-muted">{t[RSC.DATASETS_TABLE_HINT_MESSAGE]}</p>
      </div>
      {chosen !== null && (
        <dl aria-label={t[RSC.DATASETS_TABLE_INFO_LABEL]} className="grid content-start grid-cols-[auto_1fr] gap-x-3 gap-y-1 rounded-md border border-dashed border-line bg-canvas p-3 text-sm">
          <dt className="text-muted">{t[RSC.DATASETS_TABLE_ROWS_LABEL]}</dt>
          <dd>{chosen.rows.toLocaleString()}</dd>
          <dt className="text-muted">{t[RSC.DATASETS_TABLE_DIMENSIONS_LABEL]}</dt>
          <dd>{chosen.dimensions}</dd>
          {chosen.mrlDimensions !== null && (
            <>
              <dt className="text-muted">{t[RSC.DATASETS_TABLE_MRL_LABEL]}</dt>
              <dd>{chosen.mrlDimensions}</dd>
            </>
          )}
        </dl>
      )}
    </div>
  );
}
