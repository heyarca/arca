// Sidebar choices that outlive a restart and that the thread order depends on (⌘1-9 skips collapsed projects).
// One small localStorage record, read on every snapshot so a cleared store reads as the defaults.
import { useSyncExternalStore } from "react";

const KEY = "arcaSidebarPrefs";
export type SidebarPrefs = { collapsedProjects: string[]; snoozedOpen: boolean; settledOpen: boolean };
const DEFAULTS: SidebarPrefs = { collapsedProjects: [], snoozedOpen: true, settledOpen: false };
const listeners = new Set<() => void>();
let cache: { raw: string | null; value: SidebarPrefs } = { raw: null, value: DEFAULTS };

function snapshot(): SidebarPrefs {
  let raw: string | null = null;
  try { raw = localStorage.getItem(KEY); } catch { /* defaults */ }
  if (raw === cache.raw) return cache.value;
  let value = DEFAULTS;
  try {
    const parsed = raw ? JSON.parse(raw) as Partial<SidebarPrefs> : {};
    value = {
      collapsedProjects: Array.isArray(parsed.collapsedProjects) ? parsed.collapsedProjects.filter((id): id is string => typeof id === "string") : [],
      snoozedOpen: parsed.snoozedOpen ?? DEFAULTS.snoozedOpen,
      settledOpen: parsed.settledOpen ?? DEFAULTS.settledOpen,
    };
  } catch { /* defaults */ }
  cache = { raw, value };
  return value;
}

export function setSidebarPrefs(change: Partial<SidebarPrefs>) {
  const next = { ...snapshot(), ...change };
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* applies this session only */ }
  cache = { raw: null, value: next };
  for (const listener of listeners) listener();
}

export const toggleProjectCollapsed = (id: string, collapsed: boolean) => {
  const rest = snapshot().collapsedProjects.filter((value) => value !== id);
  setSidebarPrefs({ collapsedProjects: collapsed ? [...rest, id] : rest });
};

export function useSidebarPrefs(): SidebarPrefs {
  return useSyncExternalStore((listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; }, snapshot, () => DEFAULTS);
}
