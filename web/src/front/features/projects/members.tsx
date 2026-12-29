import type { Project } from "dualcontext_domain/front";
import { useEffect, useMemo, useState } from "react";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import type { Texts } from "../../i18n";

export function ProjectMembers({ project, owner, t }: { project: Project; owner: string; t: Texts }) {
  const url = `/api/project-catalog/${encodeURIComponent(project.id)}/members`;
  const [members, setMembers] = useState<string[] | null>(null);
  const [email, setEmail] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    setError("");
    void fetch(url, { signal: controller.signal }).then(async (response) => {
      if (!response.ok) throw new Error();
      const list = await response.json() as string[];
      if (!controller.signal.aborted) setMembers(list);
    }).catch(() => {
      if (!controller.signal.aborted) setError(t["app.members.failed"]);
    });
    return () => controller.abort();
  }, [url, retry, t]);

  async function change(method: "POST" | "DELETE", address: string) {
    if (busy) return;
    if (method === "DELETE" && !window.confirm(t["app.members.confirm"].replace("{email}", () => address))) return;
    setBusy(true);
    setError("");
    try {
      const response = await fetch(url, {
        method, headers: { "Content-Type": "application/json" }, body: JSON.stringify({ email: address }),
      });
      if (response.status === 400 || response.status === 409) {
        setError(t["app.members.invalid"]);
        return;
      }
      if (!response.ok) throw new Error();
      setMembers(await response.json() as string[]);
      if (method === "POST") setEmail("");
    } catch {
      setError(t["app.members.failed"]);
    } finally {
      setBusy(false);
    }
  }

  const list = useMemo(() => (
    <ul aria-labelledby="members-title" aria-live="polite" aria-busy={busy || (!members && !error)}
      className="divide-y divide-line rounded-lg border border-line bg-card text-sm">
      <li className="flex items-center justify-between gap-3 p-4">
        <bdi className="break-all">{owner}</bdi>
        <span className="shrink-0 text-muted">{t["app.members.owner"]}</span>
      </li>
      {members?.map((address) => (
        <li key={address} className="flex items-center justify-between gap-3 p-4">
          <bdi className="break-all">{address}</bdi>
          <Button variant="outline" size="sm" className="shrink-0 hover:text-danger" disabled={busy}
            onClick={() => void change("DELETE", address)}>{t["app.members.remove"]}</Button>
        </li>
      ))}
    </ul>

  ), [members, busy, error, owner, t, url]);

  return (
    <section className="grid max-w-2xl gap-5" aria-labelledby="members-title">
      <header className="grid gap-1">
        <p className="break-words text-sm text-muted">{project.name}{project.name !== project.id && <> · <bdi>{project.id}</bdi></>}</p>
        <h1 id="members-title" className="text-xl font-semibold">{t["app.members.title"]}</h1>
        <p id="members-help" className="text-sm text-muted">{t["app.members.help"]}</p>
      </header>
      <form aria-labelledby="members-title" aria-describedby="members-help" className="flex flex-wrap items-end gap-2" onSubmit={(event) => {
        event.preventDefault();
        void change("POST", email.trim());
      }}>
        <label className="grid min-w-0 flex-1 gap-1 text-sm">{t["app.members.email"]}
          <Input type="email" dir="ltr" required autoComplete="off" maxLength={254} disabled={busy || !members}
            value={email} onChange={(event) => setEmail(event.target.value)} />
        </label>
        <Button type="submit" disabled={busy || !members}>{t["app.members.add"]}</Button>
      </form>
      {error && <div role="alert" className="flex items-center gap-2 text-sm text-danger">
        {error}
        {!members && <Button variant="outline" onClick={() => setRetry(retry + 1)}>{t["app.members.retry"]}</Button>}
      </div>}
      {!members && !error && <progress aria-labelledby="members-title" />}
      {list}
      {members?.length === 0 && <p role="status" className="text-sm text-muted">{t["app.members.empty"]}</p>}
    </section>
  );
}
