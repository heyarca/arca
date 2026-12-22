import { createContext, useContext, useEffect } from "react";
import type { Translate } from "../strings/catalog";
import { rank } from "./composerMenu";
import { PLACES } from "./places";
import type { Place } from "./places";

/** One row of the ⌘K palette. Every entry calls a handler the app already has. */
export type PaletteCommand = {
  id: string; label: string; shortcut?: string; run: () => void;
  /** Other words that find it: the Wiki used to be called Memory. */
  terms?: string[];
  /** Checked each time the palette renders, for commands whose target can disappear (the diff button). */
  enabled?: () => boolean;
};
/** `detail` is a second line (project, branch or a matching message) the filter reads too. */
export type PaletteThread = { id: string; label: string; shortcut?: string; detail?: string; run: () => void };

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
  event.metaKey && !event.shiftKey && !event.altKey && (event.key.toLowerCase() === "k" || event.code === "KeyK");

/** The thread one step up (-1) or down (+1) the list; nothing at either end or when no thread is open. */
export const neighbourThread = (ids: string[], selectedId: string | null, step: -1 | 1) => {
  const at = selectedId ? ids.indexOf(selectedId) : -1;
  return at < 0 ? undefined : ids[at + step];
};

// How the list reads top to bottom; anything not named sorts last.
const ORDER = ["new-chat", "go-notetaker", "go-wiki", "go-agent", "go-world", "settings",
  "thread-previous", "thread-next", "search-chats", "terminal", "terminal-new", "diff"];
const orderOf = (id: string) => { const at = ORDER.indexOf(id); return at < 0 ? ORDER.length : at; };

/** What a "go to" command opens: a place, or the Notetaker on its Wiki side. */
export type Destination = Place | "wiki";
const DESTINATIONS: Destination[] = PLACES.flatMap((place): Destination[] => place === "notetaker" ? [place, "wiki"] : [place]);

/** The commands that live in the app shell: new chat, the places, settings, neighbouring threads. */
export function shellCommands(input: {
  t: Translate; selectedId: string | null; threadIds: string[];
  /** What is on view, which needs no command. Null in a side chat: the agent's own conversation is elsewhere. */
  here: Destination | null;
  newChat: () => void; goTo: (to: Destination) => void; openSettings: () => void; openThread: (id: string) => void;
}): PaletteCommand[] {
  const { t, threadIds } = input;
  const previous = neighbourThread(threadIds, input.selectedId, -1);
  const next = neighbourThread(threadIds, input.selectedId, 1);
  return [
    { id: "new-chat", label: t("newChat"), shortcut: t("newChatShortcut"), run: input.newChat },
    ...DESTINATIONS.filter((to) => to !== input.here).map((to): PaletteCommand => ({
      id: `go-${to}`, label: t("cpOpenPlace").replace("{place}", t(to === "wiki" ? "libraryUiWiki" : to)), run: () => input.goTo(to),
      ...(to === "wiki" ? { terms: [t("memory")] } : {}),
    })),
    { id: "settings", label: t("cpOpenSettings"), shortcut: "⌘,", run: input.openSettings },
    ...(previous ? [{ id: "thread-previous", label: t("cpPreviousChat"), shortcut: "⇧⌘[", run: () => input.openThread(previous) }] : []),
    ...(next ? [{ id: "thread-next", label: t("cpNextChat"), shortcut: "⇧⌘]", run: () => input.openThread(next) }] : []),
  ];
}

/** Recent chats by title, with ⌘1…⌘9 where the thread list already has them. */
export function threadEntries(input: {
  t: Translate; threads: { id: string; title: string; project?: string | null; branch?: string | null }[]; threadIds: string[]; openThread: (id: string) => void;
}): PaletteThread[] {
  const byId = new Map(input.threads.map((thread) => [thread.id, thread]));
  return input.threadIds.flatMap((id, index) => {
    const thread = byId.get(id);
    if (!thread) return [];
    const detail = [thread.project, thread.branch].filter(Boolean).join(" · ");
    return [{ id, label: thread.title.trim() || input.t("newChat"), shortcut: index < 9 ? `⌘${index + 1}` : undefined, ...(detail ? { detail } : {}), run: () => input.openThread(id) }];
  });
}

/**
 * Commands beyond the shell's own (T3's palette actions): add a project, a chat without a project, the sidebar,
 * the theme, and per project a new chat and pin. Each is offered only where its handler exists.
 */
export function extraCommands(input: {
  t: Translate; projects: { id: string; title: string; pinned?: boolean }[];
  addProject?: () => void; newScratch: () => void; toggleSidebar: () => void; newChatIn: (projectId: string) => void;
  pinProject?: (projectId: string, pinned: boolean) => void; setTheme: (choice: "light" | "dark" | "system") => void;
}): PaletteCommand[] {
  const { t } = input;
  const named = (key: "cpNewChatIn" | "cpPinProject" | "cpUnpinProject", project: string) => t(key).replace("{project}", project);
  return [
    ...(input.addProject ? [{ id: "add-project", label: t("cpAddProject"), run: input.addProject }] : []),
    { id: "new-scratch", label: t("cpNewScratch"), shortcut: t("newScratchShortcut"), run: input.newScratch },
    ...input.projects.map((project): PaletteCommand => ({ id: `new-chat-in:${project.id}`, label: named("cpNewChatIn", project.title), run: () => input.newChatIn(project.id) })),
    ...(input.pinProject ? input.projects.map((project): PaletteCommand => ({
      id: `pin-project:${project.id}`, label: named(project.pinned ? "cpUnpinProject" : "cpPinProject", project.title), run: () => input.pinProject!(project.id, !project.pinned),
    })) : []),
    { id: "toggle-sidebar", label: t("cpToggleSidebar"), shortcut: "⌘B", run: input.toggleSidebar },
    { id: "theme-light", label: t("cpThemeLight"), run: () => input.setTheme("light") },
    { id: "theme-dark", label: t("cpThemeDark"), run: () => input.setTheme("dark") },
    { id: "theme-system", label: t("cpThemeSystem"), run: () => input.setTheme("system") },
  ];
}

const RECENT = 8;
const MAX_MATCHES = 30;

/** Fuzzy-filters both sections with the same ranking the / and @ menus use. Empty query: every command, the most recent chats. A leading `>` asks for commands only. */
export function filterPalette(commands: PaletteCommand[], threads: PaletteThread[], query: string) {
  const actionsOnly = query.trimStart().startsWith(">");
  const needle = (actionsOnly ? query.trimStart().slice(1) : query).trim();
  const ordered = commands.filter((command) => command.enabled?.() ?? true)
    .map((command, index) => ({ command, index })).sort((a, b) => orderOf(a.command.id) - orderOf(b.command.id) || a.index - b.index).map(({ command }) => command);
  return {
    commands: rank(ordered, needle, (command) => [command.label, ...(command.terms ?? [])]),
    threads: actionsOnly ? [] : rank(threads, needle, (thread) => [thread.label, thread.detail ?? ""]).slice(0, needle ? MAX_MATCHES : RECENT),
  };
}
