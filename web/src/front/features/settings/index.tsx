import { Button } from "../../components/ui/button";
import type { Texts } from "../../i18n";
import { AccountSettings } from "../auth";
import { AiServerView } from "./ai-server";
import { HuggingFaceView } from "./huggingface";
import { RSC } from "./resource";
import { settingsHash, settingsTabs, type SettingsTab } from "./route";

export function SettingsView({ t, tab, showProject, email, ko }: {
  t: Texts; tab: SettingsTab; showProject: boolean; email: string; ko: boolean;
}) {
  const labels = {
    account: t[RSC.SETTINGS_TAB_ACCOUNT_BUTTON],
    "ai-server": t[RSC.SETTINGS_TAB_AISERVER_BUTTON],
    huggingface: t[RSC.SETTINGS_TAB_HUGGINGFACE_BUTTON],
  };
  return (
    <section aria-labelledby="settings-title" className="grid gap-4">
      <h1 id="settings-title" className="text-2xl font-semibold">{t[RSC.SETTINGS_TITLE_TEXT]}</h1>
      <div role="tablist" aria-label={t[RSC.SETTINGS_TABS_LABEL]} className="flex flex-wrap gap-2 border-b border-line">
        {settingsTabs.filter((id) => showProject || id === "account").map((id) => (
          <Button
            key={id}
            id={`settings-tab-${id}`}
            role="tab"
            variant="ghost"
            size="sm"
            aria-selected={tab === id}
            aria-controls={`settings-panel-${id}`}
            aria-current={tab === id ? "page" : undefined}
            onClick={() => { window.location.hash = settingsHash(id); }}
          >
            {labels[id]}
          </Button>
        ))}
      </div>
      <div role="tabpanel" id={`settings-panel-${tab}`} aria-labelledby={`settings-tab-${tab}`}>
        {tab === "account" && <AccountSettings email={email} ko={ko} />}
        {tab === "ai-server" && <AiServerView t={t} />}
        {tab === "huggingface" && <HuggingFaceView t={t} />}
      </div>
    </section>
  );
}
