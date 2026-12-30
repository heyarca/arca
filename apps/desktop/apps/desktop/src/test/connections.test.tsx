import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ChatConnect, ConnectionsPage } from "../components/connections/ConnectionsPage";
import { signInUrl, type ConnectionsData, type Verdict } from "../data/connections";
import type { ChatThread } from "../data/contract";
import { LanguageProvider } from "../strings/language";
import { fixtureData, startOnAgent } from "./fixtures";

const on: Verdict = { state: "on", choice: { id: "first", name: "alex@example.com", generation: "one" } };
const empty: Verdict = { state: "unchecked" };
const pending: Verdict = { state: "pending", url: "https://connect.composio.dev/link/test" };
const card = "acace001-1234-5678-1234-123456789abc";
const renderChat = (connections: ConnectionsData, latest = true) => {
  const respond = vi.fn(async () => true);
  const openMarkdownLink = vi.fn(async () => {});
  const data = fixtureData({ connections, openMarkdownLink });
  const view = render(<LanguageProvider><ChatConnect {...{ data, card, latest, respond }} /></LanguageProvider>);
  return { ...view, respond, openMarkdownLink };
};
const click = async (name: string) => {
  const button = await screen.findByRole("button", { name });
  await waitFor(() => expect(button.hasAttribute("disabled")).toBe(false));
  await act(async () => { fireEvent.click(button); });
};

describe("calendar in chat", () => {
  it("has one primary action, a secondary Mac link and details about the model and memory", async () => {
    const api = vi.fn<ConnectionsData>(async action => action === "connect" ? on : empty);
    const { container, respond, openMarkdownLink } = renderChat(api);
    await screen.findByText("Only the dates you ask about.");
    expect(container.querySelectorAll(".connection")).toHaveLength(1);
    expect(container.querySelectorAll(".primary")).toHaveLength(1);
    expect(screen.getByText(/aren’t saved to memory/)).toBeTruthy();
    expect(api.mock.calls.map(c => c[0])).toEqual(["check", "check"]);
    await click("Use this Mac’s Calendar");
    expect(api.mock.calls.at(-1)?.[1]).toMatchObject({ toolkit: "MACCALENDAR", card });
    expect(respond).toHaveBeenCalledWith(expect.stringContaining("Calendar on this Mac"));
    expect(openMarkdownLink).not.toHaveBeenCalled();
  });
  it("resumes a proven existing Google connection once without opening a login", async () => {
    const { respond, openMarkdownLink } = renderChat(async action => action === "connect" ? on : empty);
    await click("Connect Google Calendar");
    expect(respond).toHaveBeenCalledTimes(1);
    expect(respond).toHaveBeenCalledWith(expect.stringContaining("Google Calendar"));
    expect(openMarkdownLink).not.toHaveBeenCalled();
  });
  it("recovers a lost success response with the same attempt and no concurrent checks", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const api = vi.fn<ConnectionsData>(async (action, b) => {
        if (action === "connect") throw new Error("lost response");
        return b.attempt ? on : empty;
      });
      const { respond } = renderChat(api);
      await click("Connect Google Calendar");
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      expect(api.mock.calls[2]![1].attempt).toBe(api.mock.calls[3]![1].attempt);
      expect(respond).toHaveBeenCalledTimes(1);
    } finally { vi.useRealTimers(); }
  });
  it("one deadline keeps the last real reason instead of restarting on each check", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const api = vi.fn<ConnectionsData>(async (action, b) => action === "connect" ? pending : b.attempt ? { reason: "offline" } : empty);
      const { respond, openMarkdownLink } = renderChat(api);
      await click("Connect Google Calendar");
      await act(async () => { await vi.advanceTimersByTimeAsync(121000); });
      expect(openMarkdownLink).toHaveBeenCalledTimes(1);
      expect(screen.getByText(/Couldn’t check access/)).toBeTruthy();
      expect(respond).not.toHaveBeenCalled();
    } finally { vi.useRealTimers(); }
  });
  it("a stale card never sends on success or when focus sees another window’s connection", async () => {
    const { respond } = renderChat(async action => action === "connect" ? on : empty, false);
    await click("Connect Google Calendar");
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(respond).not.toHaveBeenCalled();
  });
  it("refuses lookalike sign-in links before the shell sees them", async () => {
    for (const url of ["https://connect.composio.dev.evil/link/a", "http://connect.composio.dev/link/a", "https://u@connect.composio.dev/link/a", "https://connect.composio.dev:123/link/a", "https://connect.composio.dev/"]) expect(signInUrl(url)).toBe(false);
    const { openMarkdownLink } = renderChat(async action => action === "connect" ? { ...pending, url: "https://other.example" } : empty);
    await click("Connect Google Calendar");
    expect(openMarkdownLink).not.toHaveBeenCalled();
  });
  it("cancels the one pending attempt and drops a late reply", async () => {
    let release!: (value: Verdict) => void;
    const api = vi.fn<ConnectionsData>(async action => action === "connect" ? new Promise(resolve => { release = resolve; }) : empty);
    const { respond } = renderChat(api);
    await click("Connect Google Calendar");
    await click("Cancel");
    expect(api.mock.calls.at(-1)?.[1]).toMatchObject({ attempt: api.mock.calls[2]![1].attempt, cancel: true });
    await act(async () => release(on));
    expect(respond).not.toHaveBeenCalled();
  });
  it("only two settings rows and a stale disconnect refreshes the account shown", async () => {
    const api = vi.fn<ConnectionsData>(async (action, b) => action === "disconnect"
      ? { state: "on", reason: "changed", choice: { id: "next", name: "new@example.com", generation: "two" } }
      : b.toolkit === "GOOGLECALENDAR" ? on : empty);
    const { container } = render(<LanguageProvider><ConnectionsPage data={fixtureData({ connections: api })} /></LanguageProvider>);
    await screen.findByText("alex@example.com");
    expect(container.querySelectorAll(".connection")).toHaveLength(2);
    expect(container.querySelector("h2")).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: "Disconnect" })[0]!);
    await click("Turn off for chat and meetings");
    expect(api.mock.calls.at(-1)?.[1].shown).toEqual(on.choice);
    expect(await screen.findByText("new@example.com")).toBeTruthy();
    expect(api.mock.calls.filter(c => c[0] === "disconnect")).toHaveLength(1);
  });
  it("retains the disconnect action after refusal and offline", async () => {
    for (const reason of ["refused", "offline"]) {
      const api: ConnectionsData = async action => action === "connect" ? { reason } : empty;
      const view = render(<LanguageProvider><ConnectionsPage data={fixtureData({ connections: api })} /></LanguageProvider>);
      await click("Connect Google Calendar");
      expect(screen.getAllByRole("button", { name: "Disconnect" })).toHaveLength(2);
      view.unmount();
    }
  });
  it("a calendar reply keeps notes and split blocks as text without a connection key", async () => {
    startOnAgent();
    const at = "2026-12-22T00:30:00Z";
    const fence = String.fromCharCode(96).repeat(3);
    const blocks = ["arca-note", "arca-split", "arca-connect"].map(kind => fence + kind + '\n{"to":"Other","text":"CalendarText","app":"GOOGLECALENDAR","tasks":[{"title":"one","task":"do work"},{"title":"two","task":"more"}]}\n' + fence);
    const thread: ChatThread = { id: "a".repeat(64), title: "Arca", isMain: true, createdAt: at, updatedAt: at,
      messages: [{ role: "assistant", id: "r", calendarReply: true, markdown: "Answer\n" + blocks.join("\n"), createdAt: at }] };
    const connections = vi.fn<ConnectionsData>(async () => empty);
    const { container } = render(<App data={fixtureData({ connections, listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) })} />);
    await waitFor(() => expect(container.querySelectorAll(".chat-bubble pre")).toHaveLength(3));
    expect(connections).not.toHaveBeenCalled();
  });
});
