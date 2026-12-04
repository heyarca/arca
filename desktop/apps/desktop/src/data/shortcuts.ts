// The one table of keyboard shortcuts. The app reads every shortcut from here, and the Settings
// page edits the same table; a person's choices are saved by the daemon (keybindings.json) and
// override a row's default. Other features add their rows here instead of testing keys inline.
//
// Command names follow T3 Code (`chat.new`, `commandPalette.toggle`, …) so a choice means the same
// thing in both apps. A chord is modifiers then one key: `mod+shift+n` (`mod` is ⌘ on a Mac).

import { useEffect, useSyncExternalStore } from "react";
import type { StringKey } from "../strings/catalog";
import type { AdminData, KeybindingChoices } from "./admin";

export type ShortcutRow = { command: string; label: StringKey; keys: string; group: "navigate" | "chat" | "app" };

export const SHORTCUTS: readonly ShortcutRow[] = [
  { command: "commandPalette.toggle", label: "scPalette", keys: "mod+k", group: "navigate" },
  { command: "chat.new", label: "scNewChat", keys: "mod+n", group: "chat" },
  { command: "note.new", label: "scNewNote", keys: "mod+i", group: "app" },
  { command: "thread.previous", label: "cpPreviousChat", keys: "mod+shift+[", group: "navigate" },
  { command: "thread.next", label: "cpNextChat", keys: "mod+shift+]", group: "navigate" },
  { command: "settings.open", label: "scSettings", keys: "mod+,", group: "app" },
  { command: "usage.open", label: "scUsage", keys: "mod+u", group: "app" },
  { command: "record.toggle", label: "scRecord", keys: "mod+shift+n", group: "app" },
];

/**
 * The key a press stands for. A plain letter or digit is read from `key`, so Dvorak, Colemak and
 * other layouts keep their own letters; anything else (Option and Shift change `key`, a Korean
 * layout reports a jamo) is read from the physical `code`.
 */
export function keyOf(event: Pick<KeyboardEvent, "code" | "key">): string {
  const { code, key } = event;
  if (/^[a-zA-Z0-9]$/.test(key)) return key.toLowerCase();
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1]!.toLowerCase();
  const digit = /^(?:Digit|Numpad)(\d)$/.exec(code);
  if (digit) return digit[1]!;
  const named: Record<string, string> = {
    BracketLeft: "[", BracketRight: "]", Comma: ",", Period: ".", Slash: "/", Backslash: "\\", Semicolon: ";",
    Quote: "'", Minus: "-", Equal: "=", Backquote: "`", Space: "space", Enter: "enter", Escape: "escape", Tab: "tab",
    ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
  };
  if (named[code]) return named[code]!;
  if (/^F\d{1,2}$/.test(code)) return code.toLowerCase();
  return key.toLowerCase();
}

const MODIFIER_KEYS = new Set(["Meta", "Control", "Alt", "Shift", "OS"]);
/** The chord an event is, or null while only a modifier is held. ⌘ reads as `mod`; Ctrl stays a text-editing key on the Mac. */
export function chordOf(event: Pick<KeyboardEvent, "code" | "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">): string | null {
  if (MODIFIER_KEYS.has(event.key)) return null;
  const parts: string[] = [];
  if (event.metaKey) parts.push("mod");
  if (event.altKey) parts.push("alt");
  if (event.shiftKey) parts.push("shift");
  parts.push(keyOf(event));
  return parts.join("+");
}

/** A chord a person may save: it needs ⌘, Ctrl or Option, except the function keys. */
/**
 * Chords other parts of the app (or macOS) already use. A choice may not take them: the built-in
 * action would still run beside it, and ⌘C/⌘V/⌘Q-type keys would stop working app-wide.
 */
export const RESERVED_CHORDS: ReadonlySet<string> = new Set([
  // macOS and editing
  "mod+c", "mod+v", "mod+x", "mod+a", "mod+z", "mod+shift+z", "mod+q", "mod+w", "mod+h", "mod+m", "mod+alt+h", "mod+s", "mod+f",
  // the chat, sidebar, terminal and files
  "mod+j", "mod+d", "mod+shift+d", "mod+t", "mod+p", "mod+shift+f", "mod+b", "mod+[", "mod+]",
  "mod+shift+s", "mod+shift+p", "mod+shift+c", "mod+shift+m", "mod+shift+e", "mod+alt+n",
  ...["1", "2", "3", "4", "5", "6", "7", "8", "9"].map(n => `mod+${n}`),
]);

export function savable(chord: string): boolean {
  const parts = chord.split("+");
  const key = parts[parts.length - 1] ?? "";
  if (key === "escape" || !key || RESERVED_CHORDS.has(chord)) return false;
  return /^f\d{1,2}$/.test(key) || parts.includes("mod") || parts.includes("alt");
}

/** The chord a row uses now: the person's choice, else its default. "" means none. */
export function chordFor(command: string, choices: KeybindingChoices): string {
  const row = SHORTCUTS.find(r => r.command === command);
  return Object.hasOwn(choices, command) ? choices[command]! : row?.keys ?? "";
}

/** The command a chord runs, or undefined. The first row listed wins when two share a chord. */
export function commandFor(chord: string | null, choices: KeybindingChoices): string | undefined {
  if (!chord) return undefined;
  return SHORTCUTS.find(r => chordFor(r.command, choices) === chord)?.command;
}

/** The command that already uses `chord`, other than `command`. */
export function conflictFor(command: string, chord: string, choices: KeybindingChoices): ShortcutRow | undefined {
  return SHORTCUTS.find(r => r.command !== command && chordFor(r.command, choices) === chord);
}

const SYMBOLS: Record<string, string> = { mod: "⌘", alt: "⌥", shift: "⇧", escape: "⎋", enter: "↩", space: "Space", up: "↑", down: "↓", left: "←", right: "→", tab: "⇥" };
/** `mod+shift+[` as the Mac shows it, `⇧⌘[`. */
export function chordLabel(chord: string): string {
  if (!chord) return "";
  const parts = chord.split("+");
  const key = parts.pop() ?? "";
  const order = ["alt", "shift", "mod"];
  const mods = order.filter(m => parts.includes(m)).map(m => SYMBOLS[m]);
  return [...mods, SYMBOLS[key] ?? key.toUpperCase()].join("");
}

// One shared store, so every component that reacts to a key reads the same choices.
let current: KeybindingChoices = {};
const listeners = new Set<() => void>();
const NONE: KeybindingChoices = {};
export const getShortcuts = (): KeybindingChoices => current;
export function setShortcuts(next: KeybindingChoices): void {
  current = next;
  for (const listener of listeners) listener();
}
/** The person's saved choices, re-rendering when Settings changes one. */
export function useShortcuts(): KeybindingChoices {
  return useSyncExternalStore(listener => { listeners.add(listener); return () => { listeners.delete(listener); }; }, getShortcuts, () => NONE);
}
/** Whether this key event is the command's chord now (default or the person's choice). */
export function matches(event: Parameters<typeof chordOf>[0], command: string): boolean {
  const chord = chordOf(event);
  return chord !== null && chordFor(command, current) === chord;
}
/** Loads the saved choices once, and again when Settings reports a change. Mount once, in the app shell. */
export function useLoadShortcuts(api?: Pick<AdminData, "keybindings">): void {
  useEffect(() => {
    if (!api) return;
    let alive = true;
    const read = () => { api.keybindings().then(next => { if (alive) setShortcuts(next); }, () => undefined); };
    read();
    window.addEventListener("arca:shortcuts-changed", read);
    return () => { alive = false; window.removeEventListener("arca:shortcuts-changed", read); setShortcuts(NONE); };
  }, [api]);
}

/**
 * What a key press means once the person has changed a shortcut. `{command}`: a chord they chose.
 * "displaced": the default chord of a command they moved or cleared, which must now do nothing.
 * null: the defaults apply and the key handlers run as before.
 */
export function resolveChoice(event: Parameters<typeof chordOf>[0]): { command: string } | "displaced" | null {
  const chord = chordOf(event);
  if (chord === null || Object.keys(current).length === 0) return null;
  const bound = SHORTCUTS.find(r => chordFor(r.command, current) === chord);
  if (bound) return Object.hasOwn(current, bound.command) ? { command: bound.command } : null;
  return SHORTCUTS.some(r => r.keys === chord && Object.hasOwn(current, r.command)) ? "displaced" : null;
}
