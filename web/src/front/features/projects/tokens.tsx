import { useEffect, useState, type FormEvent } from "react";
import { Button } from "../../components/ui/button";
import { Input, Select } from "../../components/ui/input";
import type { Texts } from "../../i18n";

type Token = { id: string; name: string; kind: "query" | "manage"; expiresAt: string; lastUsedAt: string | null; expired: boolean };

export function IntegrationTokens({ project, dedicated, t }: { project: string; dedicated: boolean; t: Texts }) {
  const url = `/api/projects/${encodeURIComponent(project)}/integration-tokens`;
  const endpoint = `${location.origin}/api/integrations/v1/projects/${encodeURIComponent(project)}/mcp`;
  const [tokens, setTokens] = useState<Token[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [secret, setSecret] = useState("");
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    void fetch(url, { signal: controller.signal }).then(async (response) => {
      if (!response.ok) throw new Error();
      const list = await response.json() as Token[];
      if (!controller.signal.aborted) setTokens(list);
    }).catch(() => { if (!controller.signal.aborted) setError(true); });
    return () => controller.abort();
  }, [url, revision]);

  async function change(item: Token | FormData) {
    if (busy || (!(item instanceof FormData) && !window.confirm(t["app.tokens.confirm"].replace("{name}", () => item.name)))) return;
    setBusy(true);
    setError(false);
    setSecret("");
    try {
      if (item instanceof FormData) {
        const response = await fetch(url, {
          method: "POST", headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name: item.get("name"), kind: item.get("kind"), days: Number(item.get("days")) })
        });
        if (!response.ok) throw new Error();
        setSecret((await response.json() as { token: string }).token);
      } else {
        const response = await fetch(`${url}/${item.id}`, { method: "DELETE" });
        if (!response.ok) throw new Error();
      }
      setRevision((n) => n + 1);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  const issue = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void change(new FormData(event.currentTarget));
  };
  return <section className="grid gap-3 rounded-lg border border-line bg-card p-4">
    <h2 className="font-semibold">{t["app.tokens.title"]}</h2>
    <code dir="ltr" className="break-all text-sm text-muted">{endpoint}</code>
    <p className="text-sm text-muted">{t["app.tokens.help"]}</p>
    <form className="flex flex-wrap items-end gap-3 text-sm" onSubmit={issue}>
      <label className="grid flex-1 gap-1">{t["app.tokens.name"]}<Input name="name" required maxLength={80} /></label>
      <label className="grid gap-1">{t["app.tokens.kind"]}<Select name="kind">
        <option value="query">{t["app.tokens.query"]}</option>
        {dedicated && project !== "commonsense-ko" && <option value="manage">{t["app.tokens.manage"]}</option>}
      </Select></label>
      <label className="grid w-32 gap-1">{t["app.tokens.days"]}<Input type="number" required name="days" min={1} max={365} defaultValue={30} /></label>
      <Button disabled={busy || !!secret}>{t["app.tokens.issue"]}</Button>
    </form>
    {error && <p role="alert" className="text-sm text-destructive">{t["app.tokens.failed"]}</p>}
    {secret && <div className="grid gap-2 rounded-lg border border-line bg-surface p-3 text-sm">
      <p>{t["app.tokens.once"]}</p>
      <Input readOnly dir="ltr" value={secret} onFocus={(event) => event.target.select()} aria-label={t["app.tokens.title"]} />
      <Button className="w-fit" variant="outline" size="sm" onClick={() => setSecret("")}>{t["app.tokens.close"]}</Button>
    </div>}
    <ul className="divide-y divide-line">
      {tokens.map((item) => <li key={item.id} className="flex items-center justify-between gap-3 py-3 text-sm">
        <div className="grid min-w-0 gap-1">
          <strong className="break-all">{item.name} · {t[`app.tokens.${item.kind}`]}</strong>
          <code className="break-all text-xs text-muted">{item.id}</code>
          <span className={item.expired ? "text-destructive" : "text-muted"}>{t["app.tokens.expiry"]} {new Date(item.expiresAt).toLocaleString()} · {t["app.tokens.used"]} {item.lastUsedAt ? new Date(item.lastUsedAt).toLocaleString() : "—"}</span>
        </div>
        <Button disabled={busy || !!secret} variant="outline" size="sm" onClick={() => void change(item)}>{t["app.tokens.revoke"]}</Button>
      </li>)}
    </ul>
  </section>;
}
