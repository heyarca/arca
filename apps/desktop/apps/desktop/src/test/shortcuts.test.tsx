import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const mk = (id: string, title: string, extra: Record<string, unknown> = {}) =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...extra }) as ChatThread;
const threads = [mk("one", "First"), mk("two", "Second"), mk("three", "Third")];
const body = (text: string) => screen.findByText(`Body of ${text}`);
const press = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);
const next = { key: "}", code: "BracketRight", metaKey: true, shiftKey: true };
const previous = { key: "{", code: "BracketLeft", metaKey: true, shiftKey: true };
const renderApp = (extra: Parameters<typeof fixtureData>[0] = {}) => render(<App data={fixtureData({ listChatThreads: async () => threads, ...extra })} />);

describe("⇧⌘] / ⇧⌘[ step through threads", () => {
  it("moves to the next and previous thread in list order and stops at the ends", async () => {
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "Second" }));
    await body("Second");
    press(next);
    await body("Third");
    press(next);
    expect(screen.queryByText("Body of First")).toBeNull();
    await body("Third");
    press(previous);
    await body("Second");
    press(previous);
    await body("First");
  });

  it("does nothing while a Korean IME is composing", async () => {
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "Second" }));
    await body("Second");
    press({ ...next, isComposing: true });
    press({ ...next, keyCode: 229 });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.getByText("Body of Second")).toBeTruthy();
  });

  it("does nothing behind the open ⌘K palette and shows its hint there", async () => {
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "Second" }));
    await body("Second");
    press({ key: "k", metaKey: true });
    press(next);
    expect(screen.getByRole("dialog", { name: labels.cpTitle })).toBeTruthy();
    expect(screen.getByRole("option", { name: new RegExp(`${labels.cpNextChat}.*⇧⌘\\]`) })).toBeTruthy();
    expect(screen.getByRole("option", { name: new RegExp(`${labels.cpPreviousChat}.*⇧⌘\\[`) })).toBeTruthy();
    expect(screen.getByText("Body of Second")).toBeTruthy();
  });
});

describe("⌘D toggles the diff panel", () => {
  const changed = mk("one", "Changed", { worktreePath: "/fixture/worktree", changes: [{ path: "a.ts", additions: 1, deletions: 0 }], checkpointTurns: [{ runId: "r", ordinal: 1 }] });
  const patch = { diff: "diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1 +1 @@\n-old\n+new", repositories: [] };
  const open = async () => {
    const threadDiff = vi.fn(async () => patch);
    renderApp({ listChatThreads: async () => [changed], readChatThread: async () => changed, threadDiff, turnDiff: async () => patch });
    fireEvent.click(await screen.findByRole("button", { name: "Changed" }));
    return await screen.findByRole("button", { name: labels.viewDiff });
  };

  it("opens and closes the panel, and offers the shortcut in the palette", async () => {
    const button = await open();
    press({ key: "d", metaKey: true });
    await waitFor(() => expect(button.getAttribute("aria-expanded")).toBe("true"));
    press({ key: "d", metaKey: true });
    await waitFor(() => expect(button.getAttribute("aria-expanded")).toBe("false"));
    press({ key: "k", metaKey: true });
    expect(within(screen.getByRole("dialog", { name: labels.cpTitle })).getByRole("option", { name: new RegExp(`${labels.viewDiff}.*⌘D`) })).toBeTruthy();
  });

  it("does nothing during IME composition or behind the palette", async () => {
    const button = await open();
    press({ key: "d", metaKey: true, isComposing: true });
    press({ key: "d", metaKey: true, keyCode: 229 });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    press({ key: "k", metaKey: true });
    press({ key: "d", metaKey: true });
    expect(button.getAttribute("aria-expanded")).toBe("false");
  });
});

describe("⌘N in the terminal panel opens a new terminal tab", () => {
  const openTerminal = async (slots: number[]) => {
    renderApp({ openTerminal: (_id, size) => { slots.push(size.slot!); return { write() {}, resize() {}, close() {} }; } });
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await body("First");
    fireEvent.click(await screen.findByRole("button", { name: labels.attachMenu }));
    fireEvent.click(within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole("menuitemcheckbox", { name: /terminal/i }));
    return await screen.findByRole("region", { name: labels.terminal });
  };

  it("adds a tab instead of starting a new chat, and ignores IME composition", async () => {
    // jsdom has no matchMedia; xterm reads it for the device pixel ratio.
    window.matchMedia ??= ((query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} })) as unknown as typeof window.matchMedia;
    globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
    const slots: number[] = [];
    await openTerminal(slots);
    await waitFor(() => expect(slots).toContain(0));
    // The panel remounts once the first session opens, so look it up again.
    const live = () => screen.getByRole("region", { name: labels.terminal });
    fireEvent.keyDown(live(), { key: "n", metaKey: true, isComposing: true });
    fireEvent.keyDown(live(), { key: "n", metaKey: true, keyCode: 229 });
    expect(within(live()).getAllByRole("tab")).toHaveLength(1);
    fireEvent.keyDown(live(), { key: "n", metaKey: true });
    await waitFor(() => expect(slots).toContain(1));
    expect(within(live()).getAllByRole("tab")).toHaveLength(2);
    expect(screen.getByText("Body of First")).toBeTruthy();
  });
});
