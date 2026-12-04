import { useState, type FormEvent } from "react";
import { Button } from "../../../../components/ui/button";
import { Input, Select } from "../../../../components/ui/input";
import { Field } from "../../../../components/layout";
import { api } from "../../../../lib/api";
import type { Texts } from "../../../../i18n";
import { RSC as SHARED } from "../../../../resource";
import { DEFAULT_GROUP_ID, type GroupRow, type Reload, type RouterRow } from "../../model/index";
import { RSC } from "./resource";

type Props = {
  /** 고칠 그룹. null 이면 새 그룹을 만든다. */
  group: GroupRow | null;
  routers: RouterRow[];
  t: Texts;
  onChanged: Reload;
};

/** 조사원 그룹 하나의 편집 줄: 이름 · 설명 · 할당할 라우터. 기본 그룹과 소속 조사원이 있는 그룹은 지울 수 없다. */
export function GroupRowEditor({ group, routers, t, onChanged }: Props) {
  const [name, setName] = useState(group?.name ?? "");
  const [description, setDescription] = useState(group?.description ?? "");
  const [routerId, setRouterId] = useState(String(group?.routerId ?? routers[0]?.id ?? ""));
  const [procedureRouterId, setProcedureRouterId] = useState(group?.procedureRouterId == null ? "" : String(group.procedureRouterId));
  const [state, setState] = useState<"idle" | "saved" | "failed">("idle");
  const key = group ? `group-${group.id}` : "group-new";

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await api(group ? `/researcher-groups/${group.id}` : "/researcher-groups", { method: group ? "PUT" : "POST", body: { name, description, routerId: Number(routerId), procedureRouterId: procedureRouterId === "" ? null : Number(procedureRouterId) } });
      if (!group) {
        setName("");
        setDescription("");
      }
      setState("saved");
      await onChanged();
    } catch {
      setState("failed");
    }
  };

  const remove = async () => {
    if (!group) return;
    try {
      await api(`/researcher-groups/${group.id}`, { method: "DELETE" });
      await onChanged();
    } catch {
      setState("failed");
    }
  };

  const deletable = group !== null && group.id !== DEFAULT_GROUP_ID && group.researcherCount === 0;

  return (
    <form onSubmit={submit} data-testid={key} className="grid items-end gap-3 rounded-md border border-line p-3 md:grid-cols-[1fr_1fr_1fr_1fr_auto]">
      <Field label={t[RSC.ROUTER_GROUPS_ROW_NAME_LABEL]}><Input required data-testid={`${key}-name`} value={name} onChange={(e) => setName(e.target.value)} /></Field>
      <Field label={t[SHARED.COMMON_DESCRIPTION_LABEL]}><Input data-testid={`${key}-description`} value={description} onChange={(e) => setDescription(e.target.value)} /></Field>
      <Field label={t[RSC.ROUTER_GROUPS_ROW_ROUTER_LABEL]}>
        <Select required data-testid={`${key}-router`} value={routerId} onChange={(e) => setRouterId(e.target.value)}>
          {routers.map((entry) => <option key={entry.id} value={String(entry.id)}>{entry.name}</option>)}
        </Select>
      </Field>
      <Field label={t[RSC.ROUTER_GROUPS_ROW_PROCEDUREROUTER_LABEL]}>
        <Select data-testid={`${key}-procedure-router`} value={procedureRouterId} onChange={(e) => setProcedureRouterId(e.target.value)}>
          <option value="">{t[RSC.ROUTER_GROUPS_ROW_PROCEDUREROUTER_COMMON_TEXT]}</option>
          {routers.map((entry) => <option key={entry.id} value={String(entry.id)}>{entry.name}</option>)}
        </Select>
      </Field>
      <div className="flex items-center gap-2">
        <Button type="submit" data-testid={`${key}-save`}>{t[RSC.ROUTER_GROUPS_ROW_SAVE_BUTTON]}</Button>
        {deletable && <Button type="button" variant="outline" className="text-danger" data-testid={`${key}-delete`} onClick={() => void remove()}>{t[RSC.ROUTER_GROUPS_ROW_DELETE_BUTTON]}</Button>}
      </div>
      {group && (
        <p className="text-sm text-muted md:col-span-5" data-testid={`${key}-count`}>
          {t[RSC.ROUTER_GROUPS_ROW_COUNT_LABEL]} {group.researcherCount}{group.id === DEFAULT_GROUP_ID ? ` · ${t[RSC.ROUTER_GROUPS_ROW_DEFAULT_TEXT]}` : ""}
        </p>
      )}
      {state === "saved" && <p role="status" className="text-sm text-muted md:col-span-5">{t[SHARED.COMMON_SAVED_STATUS]}</p>}
      {state === "failed" && <p role="alert" className="text-sm text-danger md:col-span-5">{t[RSC.ROUTER_GROUPS_ROW_FAILED_ALERT]}</p>}
    </form>
  );
}
