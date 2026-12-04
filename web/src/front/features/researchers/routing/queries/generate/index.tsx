import { useState } from "react";
import { Button } from "../../../../../components/ui/button";
import { Checkbox, Input } from "../../../../../components/ui/input";
import type { Texts } from "../../../../../i18n";
import { useModel } from "../../kit/use-model";
import { EvidenceList, StatusLine, expectText, kindText, purposeText } from "../../section/index";
import type { QueriesModel } from "../store";
import { RSC } from "../resource";

/** 양성(표본 청크가 답하는 질문) · 이웃 질의 생성. 저장하지 않고 보여 주며, 작성자가 고른 것만 세트에 더한다. */
export function GenerateView({ queries, t }: { queries: QueriesModel; t: Texts }) {
  const state = useModel(queries).value;
  // 생성 요청 수치와 고른 생성 질의 순번. 수명: 이 컴포넌트(생성 결과가 바뀌면 고름을 다시 한다).
  const [positive, setPositive] = useState(6);
  const [neighbor, setNeighbor] = useState(3);
  const [verifyShare, setVerifyShare] = useState(30);
  const [picked, setPicked] = useState<number[]>([]);
  const generated = state.generated;
  return (
    <div role="group" aria-labelledby="routing-generate-heading" data-testid="routing-generate" className="grid gap-2 text-sm">
      <h4 id="routing-generate-heading" className="font-semibold text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_HEADING_TEXT]}</h4>
      <div className="flex flex-wrap items-end gap-3">
        <label className="grid gap-1 text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_POSITIVE_LABEL]}<Input data-testid="routing-generate-positive" type="number" min={0} max={30} className="w-24" value={positive} onChange={(e) => setPositive(Number(e.target.value))} /></label>
        <label className="grid gap-1 text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_NEIGHBOR_LABEL]}<Input data-testid="routing-generate-neighbor" type="number" min={0} max={30} className="w-24" value={neighbor} onChange={(e) => setNeighbor(Number(e.target.value))} /></label>
        <label className="grid gap-1 text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_VERIFY_LABEL]}<Input data-testid="routing-generate-verify" type="number" min={0} max={100} step={5} className="w-24" value={verifyShare} onChange={(e) => setVerifyShare(Number(e.target.value))} /></label>
        <Button
          type="button"
          variant="outline"
          size="sm"
          data-testid="routing-generate-button"
          disabled={state.generateStatus === "running" || positive + neighbor <= 0}
          onClick={() => {
            setPicked([]);
            void queries.generate(Math.max(0, positive), Math.max(0, neighbor), Math.min(1, Math.max(0, verifyShare / 100))).then(() => setPicked(queries.value.generated.map((_, index) => index)));
          }}
        >
          {t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_BUTTON]}
        </Button>
      </div>
      <StatusLine status={state.generateStatus} testId="routing-generate" t={t} />
      {state.generateStatus === "done" && generated.length === 0 && <p className="text-muted">{t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_EMPTY_MESSAGE]}</p>}
      {generated.length > 0 && (
        <>
          <ul aria-label={t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_HEADING_TEXT]} className="grid gap-1">
            {generated.map((query, index) => (
              <li key={`${query.text}-${index}`} data-testid="routing-generated" data-kind={query.kind} className="grid gap-0.5 rounded-md border border-line p-2">
                <label className="flex items-start gap-2">
                  <Checkbox data-testid="routing-generated-pick" checked={picked.includes(index)} onChange={(e) => setPicked((now) => (e.target.checked ? [...now, index] : now.filter((x) => x !== index)))} />
                  <span>{query.text}</span>
                </label>
                <span className="text-muted">{t[kindText[query.kind]]} · {t[expectText[query.expect]]} · {t[purposeText[query.purpose]]}</span>
                <EvidenceList evidence={query.source.evidence ?? []} testId="routing-generated-evidence" t={t} />
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-2">
            <Button type="button" size="sm" data-testid="routing-generate-accept" disabled={picked.length === 0} onClick={() => void queries.acceptGenerated(picked).then(() => setPicked([]))}>
              {t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_ACCEPT_BUTTON]} ({picked.length})
            </Button>
            <Button type="button" variant="outline" size="sm" data-testid="routing-generate-discard" onClick={() => void queries.acceptGenerated([])}>
              {t[RSC.RESEARCHERS_ROUTING_QUERIES_GENERATE_DISCARD_BUTTON]}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
