export const terminalLimit = 8;

type Tab = { slot: number; name: string };
/** Two tabs shown side by side (or stacked when `vertical`); the active one is one of them. */
type Split = { slots: [number, number]; vertical: boolean };
type Tabs = { items: Tab[]; active: number; split?: Split | null };

export function readTabs(key: string): Tabs {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    if (Array.isArray(value?.items) && value.items.length > 0 && value.items.length <= terminalLimit &&
        value.items.every((tab: Tab) => tab && Number.isInteger(tab.slot) && tab.slot >= 0 && tab.slot < terminalLimit && typeof tab.name === "string") &&
        new Set(value.items.map((tab: Tab) => tab.slot)).size === value.items.length &&
        value.items.some((tab: Tab) => tab.slot === value.active)) {
      const split = value.split as Split | null | undefined;
      const kept = Array.isArray(split?.slots) && split.slots.length === 2 && split.slots[0] !== split.slots[1] &&
        split.slots.includes(value.active) && split.slots.every(slot => value.items.some((tab: Tab) => tab.slot === slot))
        ? { slots: split.slots, vertical: split.vertical === true } : null;
      return { items: value.items, active: value.active, split: kept };
    }
  } catch { /* Storage can be disabled. */ }
  return { items: [{ slot: 0, name: "" }], active: 0, split: null };
}

export function saveTabs(key: string, tabs: Tabs) {
  try { localStorage.setItem(key, JSON.stringify(tabs)); } catch { /* Keep the current session usable. */ }
}

/** The tab `by` steps from `active`, wrapping around (T3 terminal.next / terminal.previous). */
export function stepTab(items: Tab[], active: number, by: 1 | -1): number {
  const at = items.findIndex(tab => tab.slot === active);
  return items[(at + by + items.length) % items.length]!.slot;
}

/** The text to hand to the composer: the selection, else the last `lines` lines of output. */
export function outputText(selection: string, buffer: string[], lines = 200): string {
  if (selection.trim()) return selection.trimEnd();
  const rows = buffer.map(row => row.trimEnd());
  while (rows.length && !rows.at(-1)) rows.pop();
  return rows.slice(-lines).join("\n");
}
