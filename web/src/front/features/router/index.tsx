import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { RouterConfig, StageConfig } from "dualcontext_domain/common";
import { Button } from "../../components/ui/button";
import { api } from "../../lib/api";
import type { Texts } from "../../i18n";
import { RSC as SHARED } from "../../resource";
import { GroupsEditor } from "./groups/index";
import { RoutersEditor } from "./instances/index";
import type { GroupRow, RouterRow } from "./model/index";
import { PreviewPanel } from "./preview/index";
import { SplitEditor } from "./split/index";
import { StageEditor } from "./stage/index";
import { RSC } from "./resource";

type Defaults = { stage: StageConfig; prompts: { researcher: string; procedure: string; split: string } };
type Draft = { id: number; stage: StageConfig };

/**
 * 라우터: 질의 분해와 프로시저 선택(공통 설정), 조사원 선택 라우터 인스턴스(여러 개), 조사원 그룹(그룹마다 라우터 할당).
 * 조사원은 그룹에 속하고, 그룹이 할당받은 라우터가 그 그룹 조사원들 안에서 고른다. 라우터는 단계(stage)마다 라우팅 단계들을 위에서 아래로 쌓아
 * 후보를 차례로 좁힌다(예: 임베딩으로 후보를 넓게 뽑고 LLM 이 최종 선택). 저장 전에 아래 미리보기로 효과를 볼 수 있다.
 */
export function RouterView({ t }: { t: Texts }) {
  const [config, setConfig] = useState<RouterConfig | null>(null);
  const [defaults, setDefaults] = useState<Defaults | null>(null);
  const [routers, setRouters] = useState<RouterRow[] | null>(null);
  const [groups, setGroups] = useState<GroupRow[] | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [state, setState] = useState<"idle" | "saved" | "failed">("idle");

  const reloadRouting = useCallback(async () => {
    const [loadedRouters, loadedGroups] = await Promise.all([api<RouterRow[]>("/routers"), api<GroupRow[]>("/researcher-groups")]);
    setRouters(loadedRouters);
    setGroups(loadedGroups);
  }, []);

  useEffect(() => {
    Promise.all([api<RouterConfig>("/router"), api<Defaults>("/router/defaults"), reloadRouting()])
      .then(([loaded, loadedDefaults]) => {
        setConfig(loaded);
        setDefaults(loadedDefaults);
      })
      .catch(() => setState("failed"));
  }, [reloadRouting]);

  if (!config || !defaults || !routers || !groups) return state === "failed" ? <p role="alert" className="text-danger">{t[SHARED.COMMON_ERROR_ALERT]}</p> : null;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      setConfig(await api<RouterConfig>("/router", { method: "PUT", body: config }));
      setState("saved");
    } catch {
      setState("failed");
    }
  };

  return (
    <section aria-labelledby="page-title" className="grid gap-4">
      <h1 id="page-title" className="text-2xl font-semibold">{t[RSC.ROUTER_TITLE_TEXT]}</h1>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.ROUTER_HINT_MESSAGE]}</p>
      <form onSubmit={submit} className="grid gap-4" aria-labelledby="page-title">
        <SplitEditor config={config.split} t={t} onChange={(split) => setConfig({ ...config, split })} />
        <StageEditor stage="procedure" config={config.procedure} defaultPrompt={defaults.prompts.procedure} t={t} onChange={(procedure) => setConfig({ ...config, procedure })} />
        <div className="flex items-center gap-3">
          <Button type="submit">{t[SHARED.COMMON_SAVE_BUTTON]}</Button>
          {state === "saved" && <p role="status" className="text-sm text-muted">{t[SHARED.COMMON_SAVED_STATUS]}</p>}
          {state === "failed" && <p role="alert" className="text-sm text-danger">{t[SHARED.COMMON_ERROR_ALERT]}</p>}
        </div>
      </form>
      <RoutersEditor routers={routers} defaultStage={defaults.stage} defaultPrompt={defaults.prompts.researcher} t={t} onReload={reloadRouting} onDraft={setDraft} />
      <GroupsEditor groups={groups} routers={routers} t={t} onChanged={reloadRouting} />
      <PreviewPanel config={config} routers={draft ? [draft] : []} t={t} />
    </section>
  );
}
