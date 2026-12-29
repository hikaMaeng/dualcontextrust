import { useId, useMemo, useState, type KeyboardEvent } from "react";
import type { RoutingExpectation, RoutingQueryPurpose } from "dualcontext_domain/common";
import { Button } from "../../../../components/ui/button";
import { Input, Select } from "../../../../components/ui/input";
import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { RSC as CARD } from "../resource";
import { Section, StatusLine, expectText, kindText, purposeText } from "../section/index";
import type { RoutingStore } from "../store/index";
import { CandidatesView } from "./candidates/index";
import { GenerateView } from "./generate/index";
import { ImportView } from "./import/index";
import { QueryRow } from "./item/index";
import { countQueries, manualInput } from "./model";
import { RSC } from "./resource";

/** 2단계 점검 질의: 세트(종류 · 조정/확인 · 라벨 편집), 직접 추가, 생성, 로그 후보(저장된 조사원만: 서버가 조사원 id 를 요구한다), 가져오기. */
export function QueriesSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const state = useModel(store.queries).value;
  const draft = store.draft.value;
  const researchers = useModel(store.researchers).value;
  const names = useMemo(() => new Map(researchers.map((r) => [r.id, r.name])), [researchers]);
  const counts = countQueries(state.items);
  return (
    <Section name="queries" title={t[RSC.RESEARCHERS_ROUTING_QUERIES_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_QUERIES_HINT_MESSAGE]}>
      {draft.id === null && <p role="note" data-testid="routing-queries-unsaved" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_UNSAVED_MESSAGE]}</p>}
      <p data-testid="routing-queries-summary" data-total={state.items.length} data-tune={counts.tune} data-verify={counts.verify} className="text-sm text-muted">
        {t[RSC.RESEARCHERS_ROUTING_QUERIES_SUMMARY_LABEL]}: <span className="font-mono">{state.items.length}</span>
        {" · "}{t[CARD.RESEARCHERS_ROUTING_PURPOSE_TUNE_TEXT]} <span className="font-mono">{counts.tune}</span>
        {" · "}{t[CARD.RESEARCHERS_ROUTING_PURPOSE_VERIFY_TEXT]} <span className="font-mono">{counts.verify}</span>
        {(Object.keys(counts.kinds) as (keyof typeof counts.kinds)[]).map((kind) => <span key={kind}> · {t[kindText[kind]]} <span className="font-mono">{counts.kinds[kind]}</span></span>)}
      </p>
      <StatusLine status={state.status} testId="routing-queries" t={t} />
      {state.writeFailed && <p role="alert" data-testid="routing-queries-write-failed" className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_QUERIES_WRITE_FAILED_ALERT]}</p>}
      <NewQuery store={store} t={t} />
      {state.items.length === 0 && state.status !== "running" ? (
        <p data-testid="routing-queries-empty" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_EMPTY_MESSAGE]}</p>
      ) : (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_QUERIES_LIST_LABEL]} data-testid="routing-queries-list" className="grid max-h-[32rem] gap-1 overflow-y-auto">
          {state.items.map((item, index) => (
            <QueryRow
              key={store.queries.key(item)}
              item={item}
              index={index}
              names={names}
              queries={store.queries}
              t={t}
            />
          ))}
        </ul>
      )}
      <GenerateView queries={store.queries} t={t} />
      {draft.id !== null && <CandidatesView queries={store.queries} t={t} />}
      <ImportView queries={store.queries} t={t} />
    </Section>
  );
}

function NewQuery({ store, t }: { store: RoutingStore; t: Texts }) {
  // 직접 추가 입력값. 수명: 이 컴포넌트.
  const [text, setText] = useState("");
  const [expect, setExpect] = useState<RoutingExpectation>("select");
  const [purpose, setPurpose] = useState<RoutingQueryPurpose>("tune");
  // 새 질의 입력의 접근 이름: label 이 입력을 감싸지 않고 htmlFor 로 잇는다(선택지 글자가 이름에 섞이지 않게).
  // 목록 항목 입력은 「질의 n」 · 「기대 n」 · 「목적 n」이라 이 이름(「새 질의」 · 「기대」 · 「목적」)과 겹치지 않는다.
  const formId = useId();

  const add = () => {
    if (text.trim() === "") return;
    void store.queries.add([manualInput(text, store.draft.value.id, expect, purpose)]).then(() => setText(""));
  };
  // 카드는 조사원 폼 안에 있다. Enter 가 폼 저장으로 가지 않게 여기서 추가로 바꾼다.
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    add();
  };

  return (
    <div className="flex flex-wrap items-end gap-2">
      <div className="grid min-w-64 flex-1 gap-1 text-sm text-muted">
        <label htmlFor={`${formId}-text`}>{t[RSC.RESEARCHERS_ROUTING_QUERIES_NEW_TEXT_LABEL]}</label>
        <Input id={`${formId}-text`} data-testid="routing-query-new-text" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={onKey} />
      </div>
      <div className="grid gap-1 text-sm text-muted">
        <label htmlFor={`${formId}-expect`}>{t[CARD.RESEARCHERS_ROUTING_EXPECT_LABEL]}</label>
        <Select id={`${formId}-expect`} data-testid="routing-query-new-expect" className="w-auto" value={expect} onChange={(e) => setExpect(e.target.value as RoutingExpectation)}>
          {(["select", "avoid"] as const).map((value) => <option key={value} value={value}>{t[expectText[value]]}</option>)}
        </Select>
      </div>
      <div className="grid gap-1 text-sm text-muted">
        <label htmlFor={`${formId}-purpose`}>{t[CARD.RESEARCHERS_ROUTING_PURPOSE_LABEL]}</label>
        <Select id={`${formId}-purpose`} data-testid="routing-query-new-purpose" className="w-auto" value={purpose} onChange={(e) => setPurpose(e.target.value as RoutingQueryPurpose)}>
          {(["tune", "verify"] as const).map((value) => <option key={value} value={value}>{t[purposeText[value]]}</option>)}
        </Select>
      </div>
      <Button type="button" size="sm" data-testid="routing-query-add" disabled={text.trim() === ""} onClick={add}>{t[RSC.RESEARCHERS_ROUTING_QUERIES_ADD_BUTTON]}</Button>
    </div>
  );
}
