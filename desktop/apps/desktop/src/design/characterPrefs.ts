import { useSyncExternalStore } from "react";

// What the person set on "My Arca": a name for the character. Kept on this Mac in localStorage like the
// colors; one external store so the sheet and the header label change together.

export const CHARACTER_NAME_KEY = "arcaCharacterName";
export const DEFAULT_CHARACTER_NAME = "Arca";
export const MAX_NAME_LENGTH = 24;

/** Trimmed and cut to 24 characters; empty means the default name. */
export const cleanName = (raw: string) => Array.from(raw.trim()).slice(0, MAX_NAME_LENGTH).join("").trim();

const listeners = new Set<() => void>();
const read = (key: string) => { try { return localStorage.getItem(key); } catch { return null; } };
function write(key: string, value: string) {
  try { localStorage.setItem(key, value); } catch { /* lasts for this session only */ }
  listeners.forEach(notify => notify());
}
function subscribe(notify: () => void) {
  listeners.add(notify);
  window.addEventListener("storage", notify);
  return () => { listeners.delete(notify); window.removeEventListener("storage", notify); };
}

/** The saved name ("" when none). */
export function useCharacterName(): { name: string; setName: (value: string) => void } {
  const name = useSyncExternalStore(subscribe, () => cleanName(read(CHARACTER_NAME_KEY) ?? ""), () => "");
  return { name, setName: value => write(CHARACTER_NAME_KEY, cleanName(value)) };
}
