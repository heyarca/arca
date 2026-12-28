// Sidebar choices that outlive a restart and that the thread order depends on (⌘1-9 follows the project filter).
// One small localStorage record, read on every snapshot so a cleared store reads as the defaults.
import { useSyncExternalStore } from "react";

const KEY = "arcaSidebarPrefs";
/** `onlyProject`: the "show only this project" filter; the sidebar and ⌘1-9 both read it.
 *  `mainThread`: the one ongoing chat with Arca, pinned on top. The daemon owns the choice; this is a copy of
 *  its answer. `historyOpen`: the grey History fold. */
export type SidebarPrefs = { snoozedOpen: boolean; settledOpen: boolean; onlyProject: string | null; mainThread: string | null; historyOpen: boolean };
const DEFAULTS: SidebarPrefs = { snoozedOpen: true, settledOpen: false, onlyProject: null, mainThread: null, historyOpen: false };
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
      snoozedOpen: parsed.snoozedOpen ?? DEFAULTS.snoozedOpen,
      settledOpen: parsed.settledOpen ?? DEFAULTS.settledOpen,
      onlyProject: typeof parsed.onlyProject === "string" ? parsed.onlyProject : null,
      mainThread: typeof parsed.mainThread === "string" ? parsed.mainThread : null,
      historyOpen: parsed.historyOpen === true,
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

/** The main chat's thread id, read outside React (thread grouping is plain functions). */
export const mainThreadId = () => snapshot().mainThread;

export function useSidebarPrefs(): SidebarPrefs {
  return useSyncExternalStore((listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; }, snapshot, () => DEFAULTS);
}
