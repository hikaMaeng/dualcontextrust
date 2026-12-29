import { memo, useEffect, useState, type FormEvent } from "react";
import { Button } from "../../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../../components/ui/card";
import { Checkbox, Input } from "../../../components/ui/input";
import { Field } from "../../../components/layout";
import { api } from "../../../lib/api";
import type { Texts } from "../../../i18n";
import { RSC as SHARED } from "../../../resource";
import { RSC } from "./resource";

type Kind = "embedding" | "chat";
type Endpoint = { baseUrl: string; model: string; hasApiKey: boolean; /** 채팅 서버만: 컨텍스트 창(토큰). 0 = 알 수 없음. */ contextTokens?: number };
type Server = Record<Kind, Endpoint>;
type Secrets = Record<Kind, { apiKey: string; clearApiKey: boolean }>;

const noSecrets: Secrets = { embedding: { apiKey: "", clearApiKey: false }, chat: { apiKey: "", clearApiKey: false } };

export function AiServerView({ t }: { t: Texts }) {
  const [server, setServer] = useState<Server | null>(null);
  const [secrets, setSecrets] = useState<Secrets>(noSecrets);
  const [models, setModels] = useState<Record<Kind, string[]>>({ embedding: [], chat: [] });
  const [state, setState] = useState<"idle" | "saved" | "failed">("idle");

  useEffect(() => {
    api<Server>("/ai-server").then(setServer).catch(() => setState("failed"));
  }, []);

  if (!server) return state === "failed" ? <p role="alert" className="text-danger">{t[SHARED.COMMON_ERROR_ALERT]}</p> : null;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const part = (kind: Kind) => ({ baseUrl: server[kind].baseUrl, model: server[kind].model, ...secrets[kind], ...(kind === "chat" && server.chat.contextTokens !== undefined ? { contextTokens: server.chat.contextTokens } : {}) });
    try {
      setServer(await api<Server>("/ai-server", { method: "PUT", body: { embedding: part("embedding"), chat: part("chat") } }));
      setSecrets(noSecrets);
      setState("saved");
    } catch {
      setState("failed");
    }
  };

  const sections: { kind: Kind; heading: string }[] = [
    { kind: "embedding", heading: t[RSC.AISERVER_EMBEDDING_HEADING_TEXT] },
    { kind: "chat", heading: t[RSC.AISERVER_CHAT_HEADING_TEXT] }
  ];

  return (
    <section aria-labelledby="aiserver-title" className="grid gap-4">
      {/* 「설정」 화면의 h1 아래 탭 패널이므로 h2. */}
      <h2 id="aiserver-title" className="text-lg font-semibold">{t[RSC.AISERVER_TITLE_TEXT]}</h2>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.AISERVER_HINT_MESSAGE]}</p>
      <form onSubmit={submit} className="grid gap-4" aria-labelledby="aiserver-title">
        {sections.map(({ kind, heading }) => (
          <ServerCard key={kind} kind={kind} heading={heading} endpoint={server[kind]} secret={secrets[kind]}
            models={models[kind]} setServer={setServer} setSecrets={setSecrets} setModels={setModels} setState={setState} t={t} />
        ))}
        <div className="flex items-center gap-3">
          <Button type="submit">{t[SHARED.COMMON_SAVE_BUTTON]}</Button>
          {state === "saved" && <p role="status" className="text-sm text-muted">{t[SHARED.COMMON_SAVED_STATUS]}</p>}
          {state === "failed" && <p role="alert" className="text-sm text-danger">{t[SHARED.COMMON_ERROR_ALERT]}</p>}
        </div>
      </form>
    </section>
  );
}

type Setter<T> = React.Dispatch<React.SetStateAction<T>>;

const ServerCard = memo(function ServerCard({ kind, heading, endpoint, secret, models, setServer, setSecrets, setModels, setState, t }: {
  kind: Kind; heading: string; endpoint: Endpoint; secret: Secrets[Kind]; models: string[]; t: Texts;
  setServer: Setter<Server | null>; setSecrets: Setter<Secrets>; setModels: Setter<Record<Kind, string[]>>;
  setState: Setter<"idle" | "saved" | "failed">;
}) {
  const edit = (patch: Partial<Endpoint>) => setServer(all => all && ({ ...all, [kind]: { ...all[kind], ...patch } }));
  const editSecret = (patch: Partial<Secrets[Kind]>) => setSecrets(all => ({ ...all, [kind]: { ...all[kind], ...patch } }));

  // 저장하지 않은 주소로는 불러올 수 없으므로 먼저 저장한 값을 쓴다(서버가 저장된 설정으로 호출한다).
  const loadModels = async (kind: Kind) => {
    try {
      const result = await api<{ models: string[] }>(`/ai-server/models?kind=${kind}`);
      setModels(all => ({ ...all, [kind]: result.models }));
      setState("idle");
    } catch {
      setState("failed");
    }
  };

  return (
    <Card key={kind} role="group" aria-labelledby={`${kind}-heading`}>
      <CardHeader><CardTitle id={`${kind}-heading`}>{heading}</CardTitle></CardHeader>
      <CardContent className="grid gap-3">
        <Field label={t[RSC.AISERVER_URL_LABEL]}>
          <Input data-testid={`${kind}-url`} value={endpoint.baseUrl} onChange={(e) => edit({ baseUrl: e.target.value })} />
        </Field>
        <Field label={t[RSC.AISERVER_MODEL_LABEL]}>
          <Input data-testid={`${kind}-model`} list={`${kind}-models`} value={endpoint.model} onChange={(e) => edit({ model: e.target.value })} />
        </Field>
        <datalist id={`${kind}-models`}>
          {models.map((id) => <option key={id} value={id} />)}
        </datalist>
        {kind === "chat" && endpoint.contextTokens !== undefined && (
          <div className="grid gap-1">
            <Field label={t[RSC.AISERVER_CONTEXT_LABEL]}>
              <Input data-testid="chat-context" type="number" min={0} step={1000} aria-describedby="chat-context-hint" value={endpoint.contextTokens} onChange={(e) => edit({ contextTokens: Number(e.target.value) })} />
            </Field>
            <p id="chat-context-hint" className="text-xs text-muted">{t[RSC.AISERVER_CONTEXT_HINT_MESSAGE]}</p>
          </div>
        )}
        <Field label={t[RSC.AISERVER_KEY_LABEL]}>
          <Input type="password" autoComplete="off" value={secret.apiKey} onChange={(e) => editSecret({ apiKey: e.target.value })} />
        </Field>
        {endpoint.hasApiKey && (
          <div className="flex items-center gap-4 text-sm">
            <p role="status" className="text-muted">{t[RSC.AISERVER_KEYSET_STATUS]}</p>
            <label className="flex items-center gap-2"><Checkbox checked={secret.clearApiKey} onChange={(e) => editSecret({ clearApiKey: e.target.checked })} />{t[RSC.AISERVER_KEYCLEAR_LABEL]}</label>
          </div>
        )}
        <Button type="button" variant="outline" size="sm" className="justify-self-start" onClick={() => void loadModels(kind)}>{t[RSC.AISERVER_MODELS_BUTTON]}</Button>
      </CardContent>
    </Card>
  );
});
