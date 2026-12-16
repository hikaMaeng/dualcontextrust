export const settingsTabs = ["account", "ai-server", "huggingface"] as const;
export type SettingsTab = typeof settingsTabs[number];

export const settingsHash = (tab: SettingsTab): string => `#settings/${tab}`;

/** 옛 주소면 새 주소, 아니면 null. 메인 셸이 해시를 바꾸기 전에 확인한다. */
export function legacySettingsHash(hash: string): string | null {
  return hash === "#aiserver" || hash.startsWith("#aiserver/") ? settingsHash("ai-server") : null;
}

export function parseSettingsHash(hash: string): SettingsTab {
  const tab = hash.split("/")[1];
  return settingsTabs.find((entry) => entry === tab) ?? "ai-server";
}
