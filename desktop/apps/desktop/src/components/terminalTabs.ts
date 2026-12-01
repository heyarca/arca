export const terminalLimit = 8;

type Tab = { slot: number; name: string };
type Tabs = { items: Tab[]; active: number };

export function readTabs(key: string): Tabs {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    if (Array.isArray(value?.items) && value.items.length > 0 && value.items.length <= terminalLimit &&
        value.items.every((tab: Tab) => tab && Number.isInteger(tab.slot) && tab.slot >= 0 && tab.slot < terminalLimit && typeof tab.name === "string") &&
        new Set(value.items.map((tab: Tab) => tab.slot)).size === value.items.length &&
        value.items.some((tab: Tab) => tab.slot === value.active)) return value;
  } catch { /* Storage can be disabled. */ }
  return { items: [{ slot: 0, name: "" }], active: 0 };
}

export function saveTabs(key: string, tabs: Tabs) {
  try { localStorage.setItem(key, JSON.stringify(tabs)); } catch { /* Keep the current session usable. */ }
}
