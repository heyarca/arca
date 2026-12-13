// Opens Settings on a given page from outside it (⌘U opens Usage). The page is remembered until the
// sheet has mounted and read it, so a shortcut pressed while Settings is closed still lands.
let pending: string | null = null;
export const SETTINGS_SECTION_EVENT = "arca:settings-section";
export function requestSettingsSection(id: string): void {
  pending = id;
  window.dispatchEvent(new CustomEvent(SETTINGS_SECTION_EVENT, { detail: id }));
}
export function takeSettingsSection(): string | null {
  const id = pending;
  pending = null;
  return id;
}
