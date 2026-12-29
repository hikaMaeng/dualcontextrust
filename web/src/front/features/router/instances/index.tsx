import { memo, useEffect, useState, type FormEvent } from "react";
import type { StageConfig } from "dualcontext_domain/common";
import { Button } from "../../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../../components/ui/card";
import { Input, Select } from "../../../components/ui/input";
import { Field } from "../../../components/layout";
import { api } from "../../../lib/api";
import type { Texts } from "../../../i18n";
import { RSC as SHARED } from "../../../resource";
import type { Reload, RouterRow } from "../model/index";
import { StageEditor } from "../stage/index";
import { RSC } from "./resource";

type Draft = { id: number | null; name: string; stage: StageConfig };

type Props = {
  routers: RouterRow[];
  /** 새 라우터의 시작 단계와 LLM 단계의 기본 프롬프트(서버가 준다). */
  defaultStage: StageConfig;
  defaultPrompt: string;
  t: Texts;
  /** 저장 · 삭제 뒤에 목록을 다시 읽게 한다(그룹의 라우터 선택지도 바뀐다). */
  onReload: Reload;
  /** 편집 중인(저장하지 않은) 라우터 단계를 알린다. 라우팅 미리보기가 저장 전 효과를 보는 데 쓴다. */
  onDraft: (draft: { id: number; stage: StageConfig } | null) => void;
};

const NEW = "new";

/**
 * 라우터 인스턴스 편집: 이름 붙은 조사원 선택 파이프라인을 여러 개 만들고 고친다. 만든 라우터는 아래 조사원 그룹에 할당해서 쓴다.
 * 그룹이 쓰는 라우터는 지울 수 없다(서버가 거절한다).
 */
export const RoutersEditor = memo(function RoutersEditor({ routers, defaultStage, defaultPrompt, t, onReload, onDraft }: Props) {
  const [selected, setSelected] = useState<string>(routers[0] ? String(routers[0].id) : NEW);
  const [draft, setDraft] = useState<Draft>(() => (routers[0] ? { id: routers[0].id, name: routers[0].name, stage: routers[0].stage } : { id: null, name: "", stage: defaultStage }));
  const [state, setState] = useState<"idle" | "saved" | "failed">("idle");

  useEffect(() => onDraft(draft.id === null ? null : { id: draft.id, stage: draft.stage }), [draft.id, draft.stage, onDraft]);

  const choose = (value: string, from: RouterRow[] = routers) => {
    setSelected(value);
    setState("idle");
    const row = from.find((entry) => String(entry.id) === value);
    setDraft(row ? { id: row.id, name: row.name, stage: row.stage } : { id: null, name: "", stage: defaultStage });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      const saved = await api<RouterRow>(draft.id === null ? "/routers" : `/routers/${draft.id}`, { method: draft.id === null ? "POST" : "PUT", body: { name: draft.name, stage: draft.stage } });
      setSelected(String(saved.id));
      setDraft({ id: saved.id, name: saved.name, stage: saved.stage });
      setState("saved");
      await onReload();
    } catch {
      setState("failed");
    }
  };

  const remove = async () => {
    if (draft.id === null) return;
    try {
      await api(`/routers/${draft.id}`, { method: "DELETE" });
      await onReload();
      choose(NEW);
    } catch {
      setState("failed");
    }
  };

  const current = routers.find((entry) => entry.id === draft.id);

  return (
    <Card role="group" aria-labelledby="routers-heading">
      <CardHeader><CardTitle id="routers-heading">{t[RSC.ROUTER_INSTANCES_HEADING_TEXT]}</CardTitle></CardHeader>
      <CardContent className="grid gap-3">
        <p className="max-w-3xl text-sm text-muted">{t[RSC.ROUTER_INSTANCES_HINT_MESSAGE]}</p>
        <form onSubmit={submit} className="grid gap-3" aria-labelledby="routers-heading">
          <Field label={t[RSC.ROUTER_INSTANCES_SELECT_LABEL]}>
            <Select data-testid="router-instance-select" value={selected} onChange={(e) => choose(e.target.value)}>
              {routers.map((entry) => <option key={entry.id} value={String(entry.id)}>{entry.name}</option>)}
              <option value={NEW}>{t[RSC.ROUTER_INSTANCES_NEW_OPTION_TEXT]}</option>
            </Select>
          </Field>
          <Field label={t[RSC.ROUTER_INSTANCES_NAME_LABEL]}>
            <Input required data-testid="router-instance-name" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          </Field>
          {current && (
            <p data-testid="router-instance-usedby" className="text-sm text-muted">
              {t[RSC.ROUTER_INSTANCES_USEDBY_LABEL]} {current.groups.length > 0 ? current.groups.join(", ") : t[RSC.ROUTER_INSTANCES_USEDBY_NONE_TEXT]}
            </p>
          )}
          <StageEditor stage="researcher" config={draft.stage} defaultPrompt={defaultPrompt} t={t} onChange={(stage) => setDraft({ ...draft, stage })} />
          <div className="flex items-center gap-3">
            <Button type="submit" data-testid="router-instance-save">{t[RSC.ROUTER_INSTANCES_SAVE_BUTTON]}</Button>
            {draft.id !== null && <Button type="button" variant="outline" className="text-danger" data-testid="router-instance-delete" onClick={() => void remove()}>{t[RSC.ROUTER_INSTANCES_DELETE_BUTTON]}</Button>}
            {state === "saved" && <p role="status" className="text-sm text-muted">{t[SHARED.COMMON_SAVED_STATUS]}</p>}
            {state === "failed" && <p role="alert" className="text-sm text-danger">{t[RSC.ROUTER_INSTANCES_FAILED_ALERT]}</p>}
          </div>
        </form>
      </CardContent>
    </Card>
  );
});
