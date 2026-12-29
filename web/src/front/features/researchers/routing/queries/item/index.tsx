import type { QueriesModel } from "../store";
import { memo, useState } from "react";
import type { RoutingExpectation, RoutingQueryPatch, RoutingQueryPurpose } from "dualcontext_domain/common";
import { Button } from "../../../../../components/ui/button";
import { Input, Select } from "../../../../../components/ui/input";
import type { Texts } from "../../../../../i18n";
import { RSC as CARD } from "../../resource";
import { EvidenceList, expectText, kindText, purposeText } from "../../section/index";
import type { QueryItem } from "../model";
import { RSC } from "../resource";

type Props = {
  item: QueryItem;
  index: number;
  names: Map<number, string>;
  queries: QueriesModel;
  t: Texts;
};

/** 점검 질의 한 줄: 종류(읽기), 글 · 기대(라벨) · 목적(조정/확인) 편집, 삭제. 공통 세트는 읽기 전용이다. */
export const QueryRow = memo(function QueryRow({ item, index, names, queries, t }: Props) {
  const onUpdate = (patch: RoutingQueryPatch) => void queries.update(index, patch);
  const onRemove = () => void queries.remove(index);
  // 글 편집 중의 값. 칸을 떠날 때(blur) 저장한다. 수명: 이 줄.
  const [text, setText] = useState(item.text);
  const id = `routing-query-${index}`;
  const others = item.expectedOthers.map((other) => names.get(other) ?? `#${other}`);
  // 접근 이름에 순번을 붙인다(「질의 1」 · 「기대 1」 · 「목적 1」): 새 질의 입력(「새 질의」 · 「기대」 · 「목적」)과 다른 줄의 입력과 겹치지 않게.
  const ordinal = index + 1;
  return (
    <li data-testid="routing-query" data-kind={item.kind} data-purpose={item.purpose} data-expect={item.expect} data-common={item.common} data-saved={item.id !== null} className="grid gap-1 rounded-md border border-line p-2 text-sm">
      <div className="flex flex-wrap items-center gap-2 text-muted">
        <span data-testid="routing-query-kind">{t[kindText[item.kind]]}</span>
        {item.common && <span>· {t[RSC.RESEARCHERS_ROUTING_QUERIES_COMMON_TEXT]}</span>}
        {item.source.runId !== undefined && <span>· {t[RSC.RESEARCHERS_ROUTING_QUERIES_RUN_LABEL]} #{item.source.runId}</span>}
        {item.source.planItem && <span>· {t[RSC.RESEARCHERS_ROUTING_QUERIES_PLANITEM_TEXT]}</span>}
        {item.source.set && <span className="font-mono">· {item.source.set}</span>}
      </div>
      <label className="sr-only" htmlFor={`${id}-text`}>{`${t[RSC.RESEARCHERS_ROUTING_QUERIES_TEXT_LABEL]} ${ordinal}`}</label>
      <Input id={`${id}-text`} data-testid="routing-query-text" value={text} disabled={item.common} onChange={(e) => setText(e.target.value)} onBlur={() => text.trim() !== "" && text !== item.text && onUpdate({ text: text.trim() })} />
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-1 text-muted">
          {t[CARD.RESEARCHERS_ROUTING_EXPECT_LABEL]}
          <Select data-testid="routing-query-expect" aria-label={`${t[CARD.RESEARCHERS_ROUTING_EXPECT_LABEL]} ${ordinal}`} className="w-auto" value={item.expect} disabled={item.common} onChange={(e) => onUpdate({ expect: e.target.value as RoutingExpectation })}>
            {(["select", "avoid"] as const).map((value) => <option key={value} value={value}>{t[expectText[value]]}</option>)}
          </Select>
        </label>
        <label className="flex items-center gap-1 text-muted">
          {t[CARD.RESEARCHERS_ROUTING_PURPOSE_LABEL]}
          <Select data-testid="routing-query-purpose" aria-label={`${t[CARD.RESEARCHERS_ROUTING_PURPOSE_LABEL]} ${ordinal}`} className="w-auto" value={item.purpose} disabled={item.common} onChange={(e) => onUpdate({ purpose: e.target.value as RoutingQueryPurpose })}>
            {(["tune", "verify"] as const).map((value) => <option key={value} value={value}>{t[purposeText[value]]}</option>)}
          </Select>
        </label>
        {!item.common && (
          <Button type="button" variant="outline" size="sm" data-testid="routing-query-remove" onClick={onRemove}>{t[RSC.RESEARCHERS_ROUTING_QUERIES_REMOVE_BUTTON]}</Button>
        )}
      </div>
      {others.length > 0 && <p className="text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_OTHERS_LABEL]}: {others.join(", ")}</p>}
      <EvidenceList evidence={item.source.evidence ?? []} testId="routing-query-evidence" t={t} />
    </li>
  );
});
