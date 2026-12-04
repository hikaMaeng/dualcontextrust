import { useSyncExternalStore } from "react";
import { Button } from "../../components/ui/button";
import type { Texts } from "../../i18n";
import { AiServerView } from "./ai-server";
import { HuggingFaceView } from "./huggingface";
import { RSC } from "./resource";
import { parseSettingsHash, settingsHash, type SettingsTab } from "./route";

const subscribe = (onChange: () => void) => {
  window.addEventListener("hashchange", onChange);
  return () => window.removeEventListener("hashchange", onChange);
};

/** 「설정」 화면: 하위 탭(AI 서버 · 허깅페이스). 탭은 해시(`#settings/<tab>`)를 따른다. */
export function SettingsView({ t }: { t: Texts }) {
  const tab = parseSettingsHash(useSyncExternalStore(subscribe, () => window.location.hash, () => ""));
  const tabs: { id: SettingsTab; label: string }[] = [
    { id: "ai-server", label: t[RSC.SETTINGS_TAB_AISERVER_BUTTON] },
    { id: "huggingface", label: t[RSC.SETTINGS_TAB_HUGGINGFACE_BUTTON] }
  ];
  return (
    <section aria-labelledby="settings-title" className="grid gap-4">
      <h1 id="settings-title" className="text-2xl font-semibold">{t[RSC.SETTINGS_TITLE_TEXT]}</h1>
      <div role="tablist" aria-label={t[RSC.SETTINGS_TABS_LABEL]} className="flex gap-2 border-b border-line">
        {tabs.map(({ id, label }) => (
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
            {label}
          </Button>
        ))}
      </div>
      <div role="tabpanel" id={`settings-panel-${tab}`} aria-labelledby={`settings-tab-${tab}`}>
        {tab === "ai-server" && <AiServerView t={t} />}
        {tab === "huggingface" && <HuggingFaceView t={t} />}
      </div>
    </section>
  );
}
