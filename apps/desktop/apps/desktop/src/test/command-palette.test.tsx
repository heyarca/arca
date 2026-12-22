import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { filterPalette, imeActive, isPaletteShortcut, shellCommands, threadEntries } from "../data/commandPalette";
import type { PaletteCommand } from "../data/commandPalette";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, startOnAgent } from "./fixtures";

const labels = catalogs.en;
const ko = catalogs.ko;
const at = "2026-11-30T09:00:00Z";
const thread = (id: string, title: string): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }] }) as ChatThread;
const threads = [thread("a", "Release notes"), thread("b", "Weekend plan"), thread("c", "Tax filing")];
const t = (key: keyof typeof labels) => labels[key];

const command = (id: string, label: string, extra: Partial<PaletteCommand> = {}): PaletteCommand => ({ id, label, run: vi.fn(), ...extra });
const shell = (over: Partial<Parameters<typeof shellCommands>[0]> = {}) => shellCommands({
  t, here: "agent", selectedId: null, threadIds: ["a", "b", "c"], newChat: vi.fn(), goTo: vi.fn(), openSettings: vi.fn(), openThread: vi.fn(), ...over,
});

describe("command palette: command list and filter", () => {
  it("lists only existing actions: new chat, the other places, settings, with the shortcuts the app already has", () => {
    const list = shell();
    expect(list.map((c) => c.id)).toEqual(["new-chat", "go-notetaker", "go-wiki", "go-world", "settings"]);
    expect(list.map((c) => c.label)).toEqual(["New chat", "Open Notetaker", "Open Wiki", "Open World", "Open settings"]);
    expect(Object.fromEntries(list.filter((c) => c.shortcut).map((c) => [c.id, c.shortcut]))).toEqual({ "new-chat": "⌘N", settings: "⌘," });
  });

  it("leaves out what is on view and neighbours that do not exist", () => {
    const places = (here: Parameters<typeof shellCommands>[0]["here"]) => shell({ here }).map((c) => c.id).filter((id) => id.startsWith("go-"));
    expect(places("notetaker")).toEqual(["go-wiki", "go-agent", "go-world"]);
    expect(places("wiki")).toEqual(["go-notetaker", "go-agent", "go-world"]);
    expect(places("world")).toEqual(["go-notetaker", "go-wiki", "go-agent"]);
    // In a side chat the agent's own conversation is somewhere to go.
    expect(places(null)).toEqual(["go-notetaker", "go-wiki", "go-agent", "go-world"]);
    const open = vi.fn();
    const middle = shell({ selectedId: "b", openThread: open });
    middle.find((c) => c.id === "thread-previous")!.run();
    middle.find((c) => c.id === "thread-next")!.run();
    expect(open.mock.calls).toEqual([["a"], ["c"]]);
    expect(shell({ selectedId: "a" }).map((c) => c.id)).not.toContain("thread-previous");
    expect(shell({ selectedId: "c" }).map((c) => c.id)).not.toContain("thread-next");
  });

  it("titles recent chats and numbers the first nine like ⌘1…⌘9", () => {
    const open = vi.fn();
    const entries = threadEntries({ t, threads: [...threads, thread("d", "  ")], threadIds: ["c", "a", "gone", "d"], openThread: open });
    expect(entries.map((e) => [e.label, e.shortcut])).toEqual([["Tax filing", "⌘1"], ["Release notes", "⌘2"], ["New chat", "⌘4"]]);
    entries[1]!.run();
    expect(open).toHaveBeenCalledWith("a");
  });

  it("filters fuzzily by section, keeps command order and caps recent chats when the query is empty", () => {
    const commands = [command("terminal", "Show or hide terminal"), command("settings", "Open settings"), command("new-chat", "New chat")];
    const chats = Array.from({ length: 12 }, (_, i) => ({ id: `t${i}`, label: i === 3 ? "Terminal bug" : `Chat ${i}`, run: vi.fn() }));
    const all = filterPalette(commands, chats, "");
    expect(all.commands.map((c) => c.id)).toEqual(["new-chat", "settings", "terminal"]);
    expect(all.threads).toHaveLength(8);
    const some = filterPalette(commands, chats, "term");
    expect(some.commands.map((c) => c.id)).toEqual(["terminal"]);
    expect(some.threads.map((c) => c.id)).toEqual(["t3"]);
    // Letters in order still match; prefix beats substring.
    expect(filterPalette(commands, [], "ose").commands.map((c) => c.id)).toEqual(["settings"]);
    expect(filterPalette(commands, [], "nc").commands.map((c) => c.id)).toEqual(["new-chat"]);
    expect(filterPalette(commands, [], "zzz")).toEqual({ commands: [], threads: [] });
    expect(filterPalette([command("diff", "View diff", { enabled: () => false })], [], "").commands).toEqual([]);
  });

  it("finds the Wiki by its old name", () => {
    expect(filterPalette(shell(), [], "memory").commands.map((c) => c.label)).toEqual(["Open Wiki"]);
  });

  it("matches Korean labels", () => {
    const list = shellCommands({ t: (key) => ko[key], here: "agent", selectedId: null, threadIds: [], newChat: vi.fn(), goTo: vi.fn(), openSettings: vi.fn(), openThread: vi.fn() });
    expect(filterPalette(list, [], "월드").commands.map((c) => c.label)).toEqual(["월드 열기"]);
    expect(filterPalette(list, [], "설정").commands.map((c) => c.id)).toEqual(["settings"]);
  });
});

describe("command palette: IME guard", () => {
  it("treats a composing event or WebKit's keyCode 229 as the IME's", () => {
    expect(imeActive({ isComposing: true, keyCode: 75 })).toBe(true);
    expect(imeActive({ isComposing: false, keyCode: 229 })).toBe(true);
    expect(imeActive({ isComposing: false, keyCode: 13 })).toBe(false);
  });

  it("recognises ⌘K on a Korean layout, and nothing else (Ctrl+K stays a text-editing key)", () => {
    const key = (init: KeyboardEventInit) => new KeyboardEvent("keydown", init);
    expect(isPaletteShortcut(key({ key: "k", metaKey: true }))).toBe(true);
    expect(isPaletteShortcut(key({ key: "k", ctrlKey: true }))).toBe(false);
    expect(isPaletteShortcut(key({ key: "ㅏ", code: "KeyK", metaKey: true }))).toBe(true);
    expect(isPaletteShortcut(key({ key: "k" }))).toBe(false);
    expect(isPaletteShortcut(key({ key: "k", metaKey: true, shiftKey: true }))).toBe(false);
    expect(isPaletteShortcut(key({ key: "j", metaKey: true }))).toBe(false);
  });
});

const palette = () => screen.queryByRole("dialog", { name: labels.cpTitle });
const search = () => screen.getByRole("combobox", { name: labels.cpTitle });
const options = () => screen.queryAllByRole("option").map((o) => o.textContent);
const selected = () => screen.getByRole("option", { selected: true }).textContent;
const renderApp = (extra: Parameters<typeof fixtureData>[0] = {}) => render(<App data={fixtureData({ listChatThreads: async () => threads, ...extra })} />);

describe("command palette in the app", () => {
  beforeEach(startOnAgent);

  it("opens on ⌘K, closes on Esc and on ⌘K again, ignores Ctrl+K, and focuses the field", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    expect(palette()).toBeNull();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(palette()).not.toBeNull();
    expect(search()).toBe(document.activeElement);
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(palette()).toBeNull();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(palette()).toBeNull();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(palette()).not.toBeNull();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(palette()).toBeNull();
  });

  it("does not open while a Korean IME is composing", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true, isComposing: true });
    fireEvent.keyDown(window, { key: "k", metaKey: true, keyCode: 229 });
    expect(palette()).toBeNull();
  });

  it("keeps Enter, Esc and arrows for the IME inside the field", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const first = selected();
    fireEvent.keyDown(search(), { key: "ArrowDown", isComposing: true });
    expect(selected()).toBe(first);
    fireEvent.compositionStart(search());
    fireEvent.change(search(), { target: { value: "ㅅ" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(palette()).not.toBeNull();
    fireEvent.compositionEnd(search());
    // The Enter that commits the syllable arrives right after compositionend on WebKit.
    fireEvent.keyDown(search(), { key: "Enter", keyCode: 229 });
    expect(palette()).not.toBeNull();
  });

  it("lists commands then recent chats with shortcuts, filters as you type, and moves with ↑↓", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const dialog = within(palette()!);
    expect(dialog.getByText(labels.cpCommands)).toBeTruthy();
    expect(options()).toEqual([
      "New chat⌘N", "Open Notetaker", "Open Wiki", "Open World", "Open settings⌘,", "Search chats", "Show or hide terminal⌘J",
      "New chat without a project⌥⌘N", "Toggle sidebar⌘B", "Theme: light", "Theme: dark", "Theme: follow system",
      "Release notes⌘1", "Weekend plan⌘2", "Tax filing⌘3",
    ]);
    expect(selected()).toBe("New chat⌘N");
    fireEvent.keyDown(search(), { key: "ArrowDown" });
    expect(selected()).toBe("Open Notetaker");
    fireEvent.keyDown(search(), { key: "ArrowUp" });
    fireEvent.keyDown(search(), { key: "ArrowUp" });
    expect(selected()).toBe("Tax filing⌘3");
    fireEvent.change(search(), { target: { value: "tax" } });
    expect(options()).toEqual(["Tax filing⌘3"]);
    fireEvent.change(search(), { target: { value: "qqqq" } });
    expect(dialog.getByRole("status").textContent).toBe(labels.cpEmpty);
  });

  it("runs a place command with Enter and closes", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "worl" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(palette()).toBeNull();
    expect(screen.getByRole("button", { name: labels.world }).getAttribute("aria-current")).toBe("page");
    // The Wiki is a side of the Notetaker.
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "memory" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(screen.getByRole("button", { name: labels.notetaker }).getAttribute("aria-current")).toBe("page");
    expect((await screen.findByRole("button", { name: labels.libraryUiWiki })).getAttribute("aria-current")).toBe("true");
  });

  it("opens settings, and jumps to a chat by title (also by click)", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "open settings" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(await screen.findByRole("dialog", { name: labels.account })).toBeTruthy();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "weekend" } });
    fireEvent.click(screen.getByRole("option"));
    expect(within(await screen.findByRole("article")).getByText("Body of Weekend plan")).toBeTruthy();
    // Next chat from here is the third thread.
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "next chat" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(within(await screen.findByText("Body of Tax filing")).getByText("Body of Tax filing")).toBeTruthy();
  });

  it("toggles the terminal and focuses chat search through the handlers those screens already have", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: "terminal" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(await screen.findByRole("region", { name: labels.terminal })).toBeTruthy();
    // With the panel open and a shell available the palette offers a second tab; without a harness it does not.
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(search(), { target: { value: labels.terminalNew } });
    expect(options()).toEqual([]);
    fireEvent.change(search(), { target: { value: "search chats" } });
    fireEvent.keyDown(search(), { key: "Enter" });
    await waitFor(() => expect(document.activeElement).toBe(screen.getByPlaceholderText(labels.searchChatsPlaceholder)));
  });

  it("offers only what exists on other places", async () => {
    renderApp();
    await screen.findByRole("region", { name: labels.recentChats });
    fireEvent.click(screen.getByRole("button", { name: labels.world }));
    // World loads lazily; until it shows, the chat is still mounted behind it.
    await waitFor(() => expect(document.querySelector(".chat-canvas")).toBeNull());
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(options().filter((o) => /terminal|Search chats|diff/i.test(o!))).toEqual([]);
    expect(options()).toContain("Open Agent");
    expect(options()).not.toContain("Open World");
  });

  it("is in Korean for a Korean user", async () => {
    localStorage.setItem("appLanguage", "ko");
    renderApp();
    await screen.findByRole("region", { name: ko.recentChats });
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(screen.getByRole("dialog", { name: ko.cpTitle })).toBeTruthy();
    expect(screen.getByPlaceholderText(ko.cpPlaceholder)).toBeTruthy();
    expect(options().slice(0, 4)).toEqual(["새 대화⌘N", "노트테이커 열기", "위키 열기", "월드 열기"]);
  });
});
