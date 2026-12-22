import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatThread, DesktopData } from "../data/contract";
import type { Place } from "../data/places";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const at = "2026-12-04T09:00:00Z";
const thread = (id: string, title: string): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }] }) as ChatThread;
const threads = [thread("main", "Main chat"), thread("w", "Weekend plan")];
const localMeetings = { list: async () => ({ meetings: [], promises: [] }), detail: async () => { throw new Error("none"); },
  import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false };
const renderApp = (extra: Partial<DesktopData> = {}) => render(<App data={fixtureData({ localMeetings, listChatThreads: async () => threads, ...extra })} />);
const spot = (value: unknown) => localStorage.setItem("arca:lastSpot", JSON.stringify(value));
const entry = (place: Place) => within(screen.getByRole("navigation", { name: en.primaryNavigation })).getByRole("button", { name: en[place] });
const onView = (place: Place) => waitFor(() => expect(entry(place).getAttribute("aria-current")).toBe("page"));
const side = async (name: string) => expect((await screen.findByRole("button", { name })).getAttribute("aria-current")).toBe("true");

beforeEach(() => localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main" })));

describe("launch", () => {
  it("opens the Notetaker on Recordings the first time, without waiting for the chat list", async () => {
    renderApp({ listChatThreads: () => new Promise(() => {}) });
    await onView("notetaker");
    await side(en.recordings);
  });

  it("reopens the chat the person left", async () => {
    spot({ place: "agent", wiki: false, thread: "w" });
    renderApp();
    expect(await screen.findByText("Body of Weekend plan")).toBeTruthy();
    expect(screen.queryByText("Body of Main chat")).toBeNull();
  });

  it("falls back to the main chat when that chat is gone", async () => {
    spot({ place: "agent", wiki: false, thread: "deleted" });
    renderApp();
    expect(await screen.findByText("Body of Main chat")).toBeTruthy();
  });

  it("remembers the Wiki side for the next launch", async () => {
    const { unmount } = renderApp();
    fireEvent.click(await screen.findByRole("button", { name: en.libraryUiWiki }));
    await screen.findByRole("tablist", { name: en.memorySegments });
    unmount();
    renderApp();
    await onView("notetaker");
    await side(en.libraryUiWiki);
  });

  it.each([
    [{ place: "chat", thread: "w" }, "Body of Weekend plan"],
    [{ place: "chat" }, "Body of Main chat"],
    [{ place: "insights", thread: null }, "Body of Main chat"],
    [{ place: "actions", thread: null }, "Body of Main chat"],
    [{ place: "world", thread: null }, "Body of Main chat"],
  ])("opens the agent for the older spot %j", async (saved, body) => {
    spot(saved);
    renderApp();
    expect(await screen.findByText(body)).toBeTruthy();
    await onView("agent");
  });

  it.each([
    [{ place: "library", thread: "w" }, en.recordings],
    [{ place: "memory", thread: "w" }, en.libraryUiWiki],
    [{ place: "connect" }, en.recordings],
    [{ place: "toString" }, en.recordings],
    ["not a spot", en.recordings],
  ])("opens the Notetaker for the older spot %j", async (saved, name) => {
    spot(saved);
    renderApp();
    await onView("notetaker");
    await side(name);
  });
});

describe("while the chat list is still loading", () => {
  const pending = () => {
    let listed!: (rows: ChatThread[]) => void;
    const first = new Promise<ChatThread[]>((resolve) => { listed = resolve; });
    return { listChatThreads: () => first, listed: (rows: ChatThread[]) => act(async () => listed(rows)) };
  };

  it("leaves the person where they went", async () => {
    spot({ place: "agent", thread: "w" });
    const { listChatThreads, listed } = pending();
    renderApp({ listChatThreads });
    fireEvent.click(entry("notetaker"));
    await listed(threads);
    await onView("notetaker");
    expect(screen.queryByText("Body of Weekend plan")).toBeNull();
  });

  it("keeps the chat of a first message sent already, and makes it the main chat when there was none", async () => {
    localStorage.removeItem("arcaSidebarPrefs");
    const { listChatThreads, listed } = pending();
    const made = thread("made", "Plan my week");
    const send = vi.fn<DesktopData["sendChatMessage"]>(async () => ({ id: "r", role: "assistant", markdown: "On it.", createdAt: at }));
    renderApp({ listChatThreads, createChatThread: async () => ({ ...made, messages: [] }), readChatThread: async () => made, sendChatMessage: send });
    fireEvent.click(entry("agent"));
    const composer = await screen.findByRole("textbox", { name: en.talkToArca });
    fireEvent.input(composer, { target: { value: "Plan my week" } });
    fireEvent.click(screen.getByRole("button", { name: en.send }));
    expect(await screen.findByText("Body of Plan my week")).toBeTruthy();
    await listed([made, thread("side", "Weekend plan")]);
    expect(screen.getByText("Body of Plan my week")).toBeTruthy();
    expect(JSON.parse(localStorage.getItem("arcaSidebarPrefs")!).mainThread).toBe("made");
  });
});
