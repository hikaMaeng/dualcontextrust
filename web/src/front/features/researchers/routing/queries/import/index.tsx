import { useState } from "react";
import { Field } from "../../../../../components/layout";
import { Button } from "../../../../../components/ui/button";
import { Input, Textarea } from "../../../../../components/ui/input";
import type { Texts } from "../../../../../i18n";
import { useModel } from "../../kit/use-model";
import { StatusLine } from "../../section/index";
import type { QueriesModel } from "../store";
import { RSC } from "../resource";

/** 누적 평가 세트 가져오기(route-eval-set.json 같은 JSON). 붙여 넣거나 파일을 고른다. 이 조사원 이름으로 topics 를 기대값으로 바꾼다. */
export function ImportView({ queries, t }: { queries: QueriesModel; t: Texts }) {
  const state = useModel(queries).value.import;
  // 붙여 넣은 JSON 글과 세트 이름(가져오기 전 입력). 수명: 이 컴포넌트.
  const [text, setText] = useState("");
  const [set, setSet] = useState("manual-import");
  return (
    <details data-testid="routing-import" className="grid gap-2 text-sm">
      <summary className="cursor-pointer font-semibold text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_HEADING_TEXT]}</summary>
      <div className="mt-2 grid gap-2">
        <p className="max-w-3xl text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_HINT_MESSAGE]}</p>
        <Field label={t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_FILE_LABEL]}>
          <input
            data-testid="routing-import-file"
            type="file"
            accept="application/json,.json"
            className="text-sm"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void file.text().then(setText);
            }}
          />
        </Field>
        <Field label={t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_TEXT_LABEL]}>
          <Textarea data-testid="routing-import-text" className="min-h-24" value={text} onChange={(e) => setText(e.target.value)} />
        </Field>
        <Field label={t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_SET_LABEL]}>
          <Input data-testid="routing-import-set" value={set} onChange={(e) => setSet(e.target.value)} />
        </Field>
        <div>
          <Button type="button" variant="outline" size="sm" data-testid="routing-import-button" disabled={text.trim() === "" || state.status === "running"} onClick={() => void queries.importText(text, set.trim() || "manual-import")}>
            {t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_BUTTON]}
          </Button>
        </div>
        {state.error === "parse" && <p role="alert" data-testid="routing-import-parse" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_PARSE_ALERT]}</p>}
        {state.error === "empty" && <p role="alert" data-testid="routing-import-empty" className="text-danger">{t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_EMPTY_ALERT]}</p>}
        {state.error === null && <StatusLine status={state.status} testId="routing-import" t={t} />}
        {state.status === "done" && (
          <p role="status" data-testid="routing-import-done" data-added={state.added} data-skipped={state.skipped} className="text-muted">
            {t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_DONE_STATUS]}: <span className="font-mono">{state.added}</span> · {t[RSC.RESEARCHERS_ROUTING_QUERIES_IMPORT_SKIPPED_LABEL]}: <span className="font-mono">{state.skipped}</span>
          </p>
        )}
      </div>
    </details>
  );
}
