import { useEffect, useState, type FormEvent } from "react";
import type { HfSettingsView, HfVerifyResult } from "dualcontext_domain/common";
import { Button } from "../../../components/ui/button";
import { Input } from "../../../components/ui/input";
import { Field } from "../../../components/layout";
import { api } from "../../../lib/api";
import type { Texts } from "../../../i18n";
import { RSC as SHARED } from "../../../resource";
import { verifyAlertKey } from "./messages";
import { RSC } from "./resource";

type Notice = "idle" | "saved" | "cleared" | "failed";

/**
 * 허깅페이스 탭(담당 B): 토큰 입력 · 저장 여부 · 지우기 · 연결 확인(whoami 계정 이름과 권한).
 * API: GET/PUT /settings/huggingface(HfSettingsView), POST /settings/huggingface/verify(HfVerifyResult). 토큰 값은 응답에 없다.
 * 입력한 토큰은 저장 뒤 바로 비운다(화면 상태에도 남기지 않는다).
 */
export function HuggingFaceView({ t }: { t: Texts }) {
  const [settings, setSettings] = useState<HfSettingsView | null>(null);
  const [token, setToken] = useState("");
  const [notice, setNotice] = useState<Notice>("idle");
  const [verify, setVerify] = useState<HfVerifyResult | "pending" | null>(null);

  useEffect(() => {
    api<HfSettingsView>("/settings/huggingface").then(setSettings).catch(() => setNotice("failed"));
  }, []);

  const save = async (body: { token?: string; clear?: boolean }, done: Notice) => {
    try {
      setSettings(await api<HfSettingsView>("/settings/huggingface", { method: "PUT", body }));
      setToken("");
      setVerify(null);
      setNotice(done);
    } catch {
      setNotice("failed");
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (token.trim() !== "") void save({ token: token.trim() }, "saved");
  };

  const check = async () => {
    setVerify("pending");
    try {
      setVerify(await api<HfVerifyResult>("/settings/huggingface/verify", { method: "POST" }));
    } catch {
      setVerify({ ok: false, error: "upstream" });
    }
  };

  return (
    <section aria-labelledby="huggingface-title" className="grid gap-4">
      <h2 id="huggingface-title" className="text-lg font-semibold">{t[RSC.SETTINGS_HUGGINGFACE_TITLE_TEXT]}</h2>
      <p className="max-w-3xl text-sm text-muted">{t[RSC.SETTINGS_HUGGINGFACE_HINT_MESSAGE]}</p>

      {settings && (
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <p role="status" data-testid="hf-token-state" data-has-token={settings.hasToken ? "true" : "false"} className="text-muted">
            {settings.hasToken ? t[RSC.SETTINGS_HUGGINGFACE_TOKENSET_STATUS] : t[RSC.SETTINGS_HUGGINGFACE_TOKENUNSET_STATUS]}
          </p>
          {settings.updatedAt && (
            <p className="text-muted">
              {t[RSC.SETTINGS_HUGGINGFACE_UPDATED_LABEL]} <time dateTime={settings.updatedAt}>{new Date(settings.updatedAt).toLocaleString()}</time>
            </p>
          )}
          {settings.hasToken && (
            <Button type="button" variant="outline" size="sm" onClick={() => void save({ clear: true }, "cleared")}>
              {t[RSC.SETTINGS_HUGGINGFACE_CLEAR_BUTTON]}
            </Button>
          )}
        </div>
      )}

      <form onSubmit={submit} className="grid max-w-xl gap-3" aria-labelledby="huggingface-title">
        <Field label={t[RSC.SETTINGS_HUGGINGFACE_TOKEN_LABEL]}>
          <Input data-testid="hf-token" type="password" autoComplete="off" spellCheck={false} value={token} onChange={(event) => setToken(event.target.value)} />
        </Field>
        <div className="flex flex-wrap items-center gap-3">
          <Button type="submit" disabled={token.trim() === ""}>{t[SHARED.COMMON_SAVE_BUTTON]}</Button>
          <Button type="button" variant="outline" onClick={() => void check()} disabled={verify === "pending"}>
            {t[RSC.SETTINGS_HUGGINGFACE_VERIFY_BUTTON]}
          </Button>
          {notice === "saved" && <p role="status" className="text-sm text-muted">{t[SHARED.COMMON_SAVED_STATUS]}</p>}
          {notice === "cleared" && <p role="status" className="text-sm text-muted">{t[RSC.SETTINGS_HUGGINGFACE_CLEARED_STATUS]}</p>}
          {notice === "failed" && <p role="alert" className="text-sm text-danger">{t[SHARED.COMMON_ERROR_ALERT]}</p>}
        </div>
      </form>

      <div data-testid="hf-verify-result" aria-live="polite" className="grid gap-2 text-sm">
        {verify === "pending" && <p role="status" className="text-muted">{t[RSC.SETTINGS_HUGGINGFACE_VERIFYING_STATUS]}</p>}
        {verify && verify !== "pending" && verify.ok && (
          <>
            <p role="status" data-verify="ok">{t[RSC.SETTINGS_HUGGINGFACE_VERIFIED_STATUS]}</p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
              <dt className="text-muted">{t[RSC.SETTINGS_HUGGINGFACE_ACCOUNT_LABEL]}</dt>
              <dd data-testid="hf-verify-name">{verify.name ?? ""}</dd>
              <dt className="text-muted">{t[RSC.SETTINGS_HUGGINGFACE_ROLE_LABEL]}</dt>
              <dd data-testid="hf-verify-role">{verify.role ?? ""}</dd>
              {verify.orgs && verify.orgs.length > 0 && (
                <>
                  <dt className="text-muted">{t[RSC.SETTINGS_HUGGINGFACE_ORGS_LABEL]}</dt>
                  <dd data-testid="hf-verify-orgs">{verify.orgs.join(", ")}</dd>
                </>
              )}
            </dl>
          </>
        )}
        {verify && verify !== "pending" && !verify.ok && (
          <p role="alert" data-verify={verify.error ?? "error"} className="text-danger">{t[verifyAlertKey(verify.error)]}</p>
        )}
      </div>
    </section>
  );
}
