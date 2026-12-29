import React, { useEffect, useRef, useState } from "react";
import { watchCatalog } from "../projects/catalog";
import { KeyRound, LogOut } from "lucide-react";
import { Button } from "../../components/ui/button";

const copy = (ko: boolean) => ({
  login: ko ? "로그인" : "Sign in",
  logout: ko ? "로그아웃" : "Sign out",
  email: ko ? "이메일" : "Email",
  password: ko ? "비밀번호" : "Password",
  current: ko ? "현재 비밀번호" : "Current password",
  next: ko ? "새 비밀번호" : "New password",
  change: ko ? "비밀번호 변경" : "Change password",
  changeHelp: ko ? "비밀번호를 바꾸면 모든 기기에서 로그아웃됩니다." : "Changing your password signs you out on every device.",
  length: ko ? "비밀번호는 6자 이상, UTF-8 기준 256바이트 이하로 입력하세요." : "Use at least 6 characters and at most 256 UTF-8 bytes.",
  invalid: ko ? "이메일 또는 비밀번호를 확인하세요." : "Check your email or password.",
  wrongCurrent: ko ? "현재 비밀번호를 확인하세요." : "Check your current password.",
  limited: ko ? "시도 횟수가 많습니다. 잠시 후 다시 시도하세요." : "Too many attempts. Try again shortly.",
  failed: ko ? "인증 서버에 연결하지 못했습니다." : "Could not reach the sign-in service.",
  loading: ko ? "로그인 상태 확인 중" : "Checking sign-in status",
  retry: ko ? "다시 시도" : "Retry",
  cancel: ko ? "취소" : "Cancel",
});

const inputStyle = "w-full rounded-md border border-line bg-canvas px-3 py-2 text-fg";
type Account = { email: string };

function authRequest(path: string, body?: object) {
  return fetch(`/api/auth/${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });
}

export function AuthGate({ ko, children }: {
  ko: boolean;
  children: (email: string) => React.ReactNode;
}) {
  const [account, setAccount] = useState<Account | "loading" | "error" | null>("loading");
  const t = copy(ko);

  useEffect(() => {
    let request: AbortController | undefined;
    let signedInEmail: string | undefined;
    let stopCatalog: (() => void) | undefined;
    async function checkSession() {
      request?.abort();
      const controller = new AbortController();
      request = controller;
      try {
        const response = await fetch("/api/auth/session", { signal: controller.signal });
        if (controller.signal.aborted) return;
        if (response.status === 401) {
          stopCatalog?.();
          stopCatalog = undefined;
          setAccount(null);
        } else if (!response.ok) throw new Error();
        else if (location.pathname === "/compact") location.reload();
        else {
          const next = await response.json() as Account;
          if (controller.signal.aborted) return;
          // A different tab can replace the session while this tab still holds project data.
          if (signedInEmail && signedInEmail !== next.email) {
            location.reload();
            return;
          }
          signedInEmail = next.email;
          // Mount the shell with its initial permissions, without an empty navigation render.
          stopCatalog ??= watchCatalog(() => setAccount(next));
        }
      } catch {
        if (!controller.signal.aborted) {
          setAccount((current) => current === "loading" ? "error" : current);
        }
      }
    }
    void checkSession();
    window.addEventListener("focus", checkSession);
    window.addEventListener("pageshow", checkSession);
    return () => {
      window.removeEventListener("focus", checkSession);
      window.removeEventListener("pageshow", checkSession);
      request?.abort();
      stopCatalog?.();
    };
  }, []);

  if (account && typeof account === "object") return children(account.email);
  return (
    <main className="grid min-h-dvh place-items-center px-4 py-8">
      <section className="w-full max-w-sm rounded-xl border border-line bg-card p-6 sm:p-8">
        <p className="mb-5 text-sm font-medium text-muted">DualContext</p>
        {account === "loading" && <p role="status">{t.loading}</p>}
        {account === "error" && <div className="grid gap-4">
          <p role="alert">{t.failed}</p>
          <Button onClick={() => location.reload()}>{t.retry}</Button>
        </div>}
        {account === null && <SignIn ko={ko} />}
      </section>
    </main>
  );
}

function SignIn({ ko }: { ko: boolean }) {
  const t = copy(ko);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      const response = await authRequest("login", {
        email: fields.get("email"),
        password: fields.get("password"),
      });
      if (response.ok || response.status === 409) {
        location.reload();
        return;
      }
      setError(response.status === 401 ? t.invalid : response.status === 429 ? t.limited : t.failed);
    } catch {
      setError(t.failed);
    }
    setBusy(false);
  }

  return <>
    <h1 className="mb-5 text-2xl font-semibold">{t.login}</h1>
    <form onSubmit={submit} className="grid gap-4">
      <label className="grid gap-1.5 text-sm">
        {t.email}
        <input name="email" type="email" autoComplete="username" maxLength={254} required className={inputStyle} />
      </label>
      <label className="grid gap-1.5 text-sm">
        {t.password}
        <input name="password" type="password" autoComplete="current-password" maxLength={256} required className={inputStyle} />
      </label>
      {error && <p role="alert" className="text-sm text-danger">{error}</p>}
      <Button type="submit" disabled={busy}>{t.login}</Button>
    </form>
  </>;
}

export function AccountSettings({ email, ko }: { email: string; ko: boolean }) {
  const t = copy(ko);
  const dialog = useRef<HTMLDialogElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [logoutError, setLogoutError] = useState(false);

  async function logout() {
    setBusy(true);
    setLogoutError(false);
    try {
      const response = await authRequest("logout");
      if (!response.ok) throw new Error();
      location.reload();
    } catch {
      setLogoutError(true);
      setBusy(false);
    }
  }

  async function change(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    const currentPassword = String(fields.get("current"));
    const newPassword = String(fields.get("new"));
    if (Array.from(newPassword).length < 6 || new TextEncoder().encode(newPassword).length > 256) {
      setError(t.length);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const response = await authRequest("password", { currentPassword, newPassword });
      if (response.ok) {
        location.reload();
        return;
      }
      setError(response.status === 401 ? t.wrongCurrent : response.status === 429 ? t.limited : t.failed);
    } catch {
      setError(t.failed);
    }
    setBusy(false);
  }

  return <div className="grid max-w-lg gap-4 rounded-lg border border-line bg-card p-5">
    <div>
      <h2 className="text-sm text-muted">{t.email}</h2>
      <p className="mt-1 wrap-anywhere font-medium"><bdi>{email}</bdi></p>
    </div>
    <div className="flex flex-wrap gap-2">
      <Button size="sm" variant="outline" disabled={busy} onClick={() => dialog.current?.showModal()}>
        <KeyRound aria-hidden="true" className="size-4" />{t.change}
      </Button>
      <Button size="sm" variant="ghost" disabled={busy} onClick={() => void logout()}>
        <LogOut aria-hidden="true" className="size-4" />{t.logout}
      </Button>
    </div>
    {logoutError && <p role="alert" className="text-sm text-danger">{t.failed}</p>}
    <dialog
      ref={dialog}
      aria-labelledby="password-heading"
      onCancel={(event) => { if (busy) event.preventDefault(); }}
      onClose={() => {
        dialog.current?.querySelector("form")?.reset();
        setError("");
      }}
      className="m-auto w-[min(28rem,calc(100%-2rem))] rounded-xl border border-line bg-card p-6 text-fg backdrop:bg-black/65"
    >
      <form onSubmit={change} className="grid gap-4">
        <h2 id="password-heading" className="text-lg font-semibold">{t.change}</h2>
        <p className="text-sm text-muted">{t.changeHelp}</p>
        <input type="email" name="email" autoComplete="username" value={email} readOnly hidden />
        <label className="grid gap-1.5 text-sm">
          {t.current}
          <input name="current" type="password" autoComplete="current-password" maxLength={256} required className={inputStyle} />
        </label>
        <label className="grid gap-1.5 text-sm">
          {t.next}
          <input name="new" type="password" autoComplete="new-password" maxLength={256} required className={inputStyle}
            aria-describedby="password-length" aria-invalid={error === t.length} />
        </label>
        <p id="password-length" role={error === t.length ? "alert" : undefined}
          className={error === t.length ? "text-sm text-danger" : "text-xs text-muted"}>{t.length}</p>
        {error && error !== t.length && <p role="alert" className="text-sm text-danger">{error}</p>}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" disabled={busy} onClick={() => dialog.current?.close()}>{t.cancel}</Button>
          <Button type="submit" disabled={busy}>{t.change}</Button>
        </div>
      </form>
    </dialog>
  </div>;
}
