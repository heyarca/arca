import { useSyncExternalStore } from "react";

// What the person set on "My Arca": a name for the character and whether it strolls along the
// bottom of the chat. Kept on this Mac in localStorage like the colors; one external store so the
// sheet, the header label and the walking pet change together.

export const CHARACTER_NAME_KEY = "arcaCharacterName";
export const CHARACTER_WALK_KEY = "arcaCharacterWalk";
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

/** Walking Arca: on unless switched off. */
export function useCharacterWalk(): { walk: boolean; setWalk: (on: boolean) => void } {
  const walk = useSyncExternalStore(subscribe, () => read(CHARACTER_WALK_KEY) !== "off", () => true);
  return { walk, setWalk: on => write(CHARACTER_WALK_KEY, on ? "on" : "off") };
}
