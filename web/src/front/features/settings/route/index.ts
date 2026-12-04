/** 설정의 해시 경로: `#settings/ai-server`(기본), `#settings/huggingface`. 옛 주소 `#aiserver` 는 `#settings/ai-server` 로 보낸다. */
export type SettingsTab = "ai-server" | "huggingface";

export const settingsTabs: SettingsTab[] = ["ai-server", "huggingface"];

export const settingsHash = (tab: SettingsTab): string => `#settings/${tab}`;

/** 옛 주소면 새 주소, 아니면 null. 메인 셸이 해시를 바꾸기 전에 확인한다. */
export function legacySettingsHash(hash: string): string | null {
  return hash === "#aiserver" || hash.startsWith("#aiserver/") ? settingsHash("ai-server") : null;
}

export function parseSettingsHash(hash: string): SettingsTab {
  const tab = hash.split("/")[1];
  return settingsTabs.find((entry) => entry === tab) ?? "ai-server";
}
