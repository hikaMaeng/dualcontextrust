import { useEffect, useState } from "react";
import type { Researcher, RoutingExpectation, RoutingQueryPurpose, RunLabelRequest, RunLabelResponse } from "dualcontext_domain/common";
import { Button } from "../../../../../../../../components/ui/button";
import { Select } from "../../../../../../../../components/ui/input";
import type { Texts } from "../../../../../../../../i18n";
import { api } from "../../../../../../../../lib/api";
import type { PanelProps } from "../../../../types";
import { labelRows } from "./model";
import { RSC } from "./resource";

type Saved = RoutingExpectation | "failed";

/**
 * 실행 로그 라우팅 표의 라벨: 조사원마다 「골랐어야 함 / 고르지 말았어야 함」을 달면 이 실행의 질의를 복사해 그 조사원의 평가 질의로 저장한다
 * (POST /routing-queries/from-run, 로그는 500건만 남는다). 끝난 실행에만 보인다.
 */
export function RunRoutingLabels({ detail, t }: Pick<PanelProps, "detail" | "t">) {
  // 조사원 목록(이름 → id). 수명: 이 패널. 한 번 읽는다.
  const [researchers, setResearchers] = useState<{ id: number; name: string }[]>([]);
  // 이 패널에서 단 라벨(이름 → 결과). 수명: 이 패널(실행을 바꾸면 패널이 새로 그려진다).
  const [saved, setSaved] = useState<Record<string, Saved>>({});
  const [purpose, setPurpose] = useState<RoutingQueryPurpose>("tune");
  useEffect(() => {
    let alive = true;
    api<Researcher[]>("/researchers").then((list) => alive && setResearchers(list.map(({ id, name }) => ({ id, name }))), () => undefined);
    return () => {
      alive = false;
    };
  }, []);
  if (detail.status === "running") return null;
  const rows = labelRows(detail.routing, detail.pairs.map((pair) => pair.researcher), researchers);
  if (rows.length === 0) return null;

  const label = async (name: string, id: number, expect: RoutingExpectation) => {
    const body: RunLabelRequest = { runId: detail.id, researcherId: id, expect, purpose };
    try {
      await api<RunLabelResponse>("/routing-queries/from-run", { method: "POST", body });
      setSaved((now) => ({ ...now, [name]: expect }));
    } catch {
      setSaved((now) => ({ ...now, [name]: "failed" }));
    }
  };

  return (
    <section aria-labelledby="run-routing-labels-heading" data-testid="run-routing-labels" className="grid gap-2">
      <h3 id="run-routing-labels-heading" className="text-sm font-semibold text-muted">{t[RSC.RUNS_ROUTING_LABEL_HEADING_TEXT]}</h3>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.RUNS_ROUTING_LABEL_HINT_MESSAGE]}</p>
      <label className="flex max-w-xs items-center gap-2 text-sm text-muted">
        {t[RSC.RUNS_ROUTING_LABEL_PURPOSE_LABEL]}
        <Select data-testid="run-routing-label-purpose" className="w-auto" value={purpose} onChange={(e) => setPurpose(e.target.value as RoutingQueryPurpose)}>
          <option value="tune">{t[RSC.RUNS_ROUTING_LABEL_PURPOSE_TUNE_TEXT]}</option>
          <option value="verify">{t[RSC.RUNS_ROUTING_LABEL_PURPOSE_VERIFY_TEXT]}</option>
        </Select>
      </label>
      <ul className="grid gap-1 text-sm">
        {rows.map((row) => {
          const state = saved[row.name];
          return (
            <li key={row.name} data-testid="run-routing-label" data-researcher={row.name} data-selected={row.selected} data-saved={state ?? ""} className="flex flex-wrap items-center gap-2">
              <span className="inline-block w-14 font-mono">{row.score === null ? "-" : row.score.toFixed(3)}</span>
              <span className={row.selected ? "text-fg" : "text-muted"}>{row.name} · {row.selected ? t[RSC.RUNS_ROUTING_LABEL_SELECTED_TEXT] : t[RSC.RUNS_ROUTING_LABEL_EXCLUDED_TEXT]}</span>
              {row.id === null ? (
                <span className="text-muted">{t[RSC.RUNS_ROUTING_LABEL_UNKNOWN_TEXT]}</span>
              ) : (
                <>
                  <Button type="button" variant="outline" size="sm" data-testid="run-routing-label-select" onClick={() => void label(row.name, row.id as number, "select")}>{t[RSC.RUNS_ROUTING_LABEL_SHOULD_SELECT_BUTTON]}</Button>
                  <Button type="button" variant="outline" size="sm" data-testid="run-routing-label-avoid" onClick={() => void label(row.name, row.id as number, "avoid")}>{t[RSC.RUNS_ROUTING_LABEL_SHOULD_AVOID_BUTTON]}</Button>
                </>
              )}
              {state === "select" && <span role="status" className="text-muted">{t[RSC.RUNS_ROUTING_LABEL_SAVED_SELECT_STATUS]}</span>}
              {state === "avoid" && <span role="status" className="text-muted">{t[RSC.RUNS_ROUTING_LABEL_SAVED_AVOID_STATUS]}</span>}
              {state === "failed" && <span role="alert" className="text-danger">{t[RSC.RUNS_ROUTING_LABEL_FAILED_ALERT]}</span>}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
