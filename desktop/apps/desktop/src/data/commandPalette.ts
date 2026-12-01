import { createContext, useContext, useEffect } from "react";
import type { Translate } from "../strings/catalog";
import { rank } from "./composerMenu";

/** One row of the ⌘K palette. Every entry calls a handler the app already has. */
export type PaletteCommand = {
  id: string; label: string; shortcut?: string; run: () => void;
  /** Checked each time the palette renders, for commands whose target can disappear (the diff button). */
  enabled?: () => boolean;
};
export type PaletteThread = { id: string; label: string; shortcut?: string; run: () => void };

/** Screens and components that own a handler register it here while they are mounted, so a palette entry exists exactly when its action does. */
export type CommandRegistry = Map<string, PaletteCommand[]>;
export const CommandRegistryContext = createContext<CommandRegistry | null>(null);

export function useRegisterCommands(owner: string, commands: PaletteCommand[]) {
  const registry = useContext(CommandRegistryContext);
  // Every render, so a registered handler never closes over old state.
  useEffect(() => {
    if (!registry) return;
    registry.set(owner, commands);
    return () => { registry.delete(owner); };
  });
}

/** An IME is composing (or just committed on WebKit, which reports keyCode 229): the key belongs to the IME. */
export const imeActive = (event: { isComposing?: boolean; keyCode?: number }) => Boolean(event.isComposing) || event.keyCode === 229;

export const isPaletteShortcut = (event: KeyboardEvent) =>
  (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && (event.key.toLowerCase() === "k" || event.code === "KeyK");

/** The thread one step up (-1) or down (+1) the list; nothing at either end or when no thread is open. */
export const neighbourThread = (ids: string[], selectedId: string | null, step: -1 | 1) => {
  const at = selectedId ? ids.indexOf(selectedId) : -1;
  return at < 0 ? undefined : ids[at + step];
};

// How the list reads top to bottom; anything not named sorts last.
const ORDER = ["new-chat", "go-chat", "go-memory", "go-insights", "go-connect", "go-world", "settings",
  "thread-previous", "thread-next", "search-chats", "terminal", "terminal-new", "diff"];
const orderOf = (id: string) => { const at = ORDER.indexOf(id); return at < 0 ? ORDER.length : at; };

const PLACES = ["chat", "memory", "insights", "connect", "world"] as const;
export type PalettePlace = typeof PLACES[number] | "library" | "actions";

/** The commands that live in the app shell: new chat, the five tabs, settings, neighbouring threads. */
export function shellCommands(input: {
  t: Translate; place: PalettePlace; selectedId: string | null; threadIds: string[];
  newChat: () => void; goTo: (place: typeof PLACES[number]) => void; openSettings: () => void; openThread: (id: string) => void;
}): PaletteCommand[] {
  const { t, threadIds } = input;
  const previous = neighbourThread(threadIds, input.selectedId, -1);
  const next = neighbourThread(threadIds, input.selectedId, 1);
  const here = input.place === "library" ? "memory" : input.place;
  return [
    { id: "new-chat", label: t("newChat"), shortcut: t("newChatShortcut"), run: input.newChat },
    ...PLACES.filter((place) => place !== here).map((place): PaletteCommand =>
      ({ id: `go-${place}`, label: t("cpOpenPlace").replace("{place}", t(place)), run: () => input.goTo(place) })),
    { id: "settings", label: t("cpOpenSettings"), shortcut: "⌘,", run: input.openSettings },
    ...(previous ? [{ id: "thread-previous", label: t("cpPreviousChat"), shortcut: "⇧⌘[", run: () => input.openThread(previous) }] : []),
    ...(next ? [{ id: "thread-next", label: t("cpNextChat"), shortcut: "⇧⌘]", run: () => input.openThread(next) }] : []),
  ];
}

/** Recent chats by title, with ⌘1…⌘9 where the thread list already has them. */
export function threadEntries(input: {
  t: Translate; threads: { id: string; title: string }[]; threadIds: string[]; openThread: (id: string) => void;
}): PaletteThread[] {
  const byId = new Map(input.threads.map((thread) => [thread.id, thread]));
  return input.threadIds.flatMap((id, index) => {
    const thread = byId.get(id);
    return thread ? [{ id, label: thread.title.trim() || input.t("newChat"), shortcut: index < 9 ? `⌘${index + 1}` : undefined, run: () => input.openThread(id) }] : [];
  });
}

const RECENT = 8;
const MAX_MATCHES = 30;

/** Fuzzy-filters both sections with the same ranking the / and @ menus use. Empty query: every command, the most recent chats. */
export function filterPalette(commands: PaletteCommand[], threads: PaletteThread[], query: string) {
  const needle = query.trim();
  const ordered = commands.filter((command) => command.enabled?.() ?? true)
    .map((command, index) => ({ command, index })).sort((a, b) => orderOf(a.command.id) - orderOf(b.command.id) || a.index - b.index).map(({ command }) => command);
  return {
    commands: rank(ordered, needle, (command) => [command.label]),
    threads: rank(threads, needle, (thread) => [thread.label]).slice(0, needle ? MAX_MATCHES : RECENT),
  };
}
