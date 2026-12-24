// Regression tests for the read-only Briefings conversation: the reserved
// thread renders without any mutation surface, briefing provenance expands with
// quotes/dates/links through the external-link guard, "Ask about this" drafts a
// normal new chat without auto-sending, and the chat-event refresh updates the
// open briefing thread in place.

import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { catalogs } from "../strings/catalog";
import { dateAndTime } from "../strings/format";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const DAY = "2026-12-01T08:01:00+09:00";

function briefingThread(extraMessages: { id: string; role: "assistant"; markdown: string; createdAt: string }[] = []) {
  return {
    id: "arca-briefings", title: "Briefings", createdAt: DAY, updatedAt: DAY, briefing: true,
    messages: [{
      id: "brief-msg-1", role: "assistant" as const, markdown: "Morning brief: **deadline tomorrow**.", createdAt: DAY,
      briefing: {
        id: "brief-msg-1", kind: "morning" as const,
        sources: [
          { id: "s1", kind: "web" as const, title: "Devpost rules", excerpt: "Submissions close at 9 a.m. KST.", url: "https://example.invalid/rules", fetchedAt: DAY, recordId: null },
          { id: "s2", kind: "promise" as const, title: "Ship-demo promise", excerpt: "I will ship the demo by Friday.", url: null, fetchedAt: DAY, recordId: "rec-7" },
        ],
      },
    }, ...extraMessages],
  };
}

function briefingApp() {
  const plain = fixtureData();
  const sendChatMessage = vi.fn(plain.sendChatMessage);
  const openMarkdownLink = vi.fn(async () => {});
  let thread = briefingThread();
  const readChatThread = vi.fn(async () => thread);
  const listChatThreads = vi.fn(async () => [thread]);
  let notify: ((threadId: string) => void) | null = null;
  const data = fixtureData({
    sendChatMessage,
    openMarkdownLink,
    readChatThread,
    listChatThreads,
    manageChatThread: vi.fn(async () => {}),
    listChatProviders: async () => [{ id: "codex", driver: "codex", name: "Codex", available: true, authStatus: "authenticated" as const, state: "ready" as const, models: [{ id: "codex-default", name: "Codex", reasoningLevels: [], speedTiers: [] }], accessModes: [] }],
    chatAlerts: {
      enabled: async () => true,
      setEnabled: async () => {},
      onOpen: () => () => {},
      onQuestionsChanged: (listener: (threadId: string) => void) => { notify = listener; return () => { notify = null; }; },
    },
  });
  const view = render(<App data={data} />);
  return { view, data, sendChatMessage, openMarkdownLink, readChatThread, listChatThreads,
    openBriefings: async () => {
      fireEvent.click(await screen.findByRole("button", { name: labels.history }));
      fireEvent.click(within(await screen.findByRole("region", { name: labels.sectionSettled })).getByRole("button", { name: new RegExp(labels.sectionSettled) }));
      fireEvent.click(await screen.findByRole("button", { name: "Briefings" }));
      const article = await screen.findByRole("article");
      expect(article.textContent).toContain("Morning brief:");
    },
    commitBrief: (markdown: string) => {
      thread = { ...thread, messages: [...thread.messages, { id: `brief-${thread.messages.length + 1}`, role: "assistant" as const, markdown, createdAt: DAY }] };
    },
    // Clear history: the daemon hides the bodies and emits the (muted) event.
    clearBriefs: () => { thread = { ...thread, messages: [] }; },
    notifyThread: () => notify?.("arca-briefings") };
}

describe("briefings conversation", () => {
  it("opens the reserved thread from History and renders it read-only", async () => {
    const app = briefingApp();
    await app.openBriefings();
    // No composer, send, tools or git surfaces in the reserved thread.
    expect(screen.queryByRole("textbox", { name: labels.talkToArca })).toBeNull();
    expect(screen.queryByRole("button", { name: labels.attachMenu })).toBeNull();
    expect(screen.queryByRole("button", { name: labels.send })).toBeNull();
    expect(screen.queryByRole("button", { name: labels.chatStop })).toBeNull();
    expect(document.querySelector(".git-card")).toBeNull();
  });

  it("expands provenance with quotes, dates and guarded source links", async () => {
    const app = briefingApp();
    await app.openBriefings();
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSources }));
    const details = screen.getByRole("region", { name: labels.briefingSources });
    expect(within(details).getByText("Submissions close at 9 a.m. KST.")).toBeTruthy();
    expect(within(details).getByText("I will ship the demo by Friday.")).toBeTruthy();
    expect(details.textContent).toContain(labels.briefingSourceFetched.replace("{time}", dateAndTime(DAY, "en")));
    // Exactly one link: the verified web snapshot, through the external-link guard.
    // The local promise keeps its quoted evidence with no fabricated link.
    const links = within(details).getAllByRole("button").filter((button) => button.textContent === "https://example.invalid/rules");
    expect(links).toHaveLength(1);
    fireEvent.click(links[0]!);
    expect(app.openMarkdownLink).toHaveBeenCalledWith("https://example.invalid/rules");
    expect(within(details).getByText(labels.briefingSourcePromise)).toBeTruthy();
  });

  it("does not offer thread management for the reserved thread", async () => {
    const app = briefingApp();
    await app.openBriefings();
    fireEvent.contextMenu(screen.getByRole("button", { name: "Briefings" }));
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.doubleClick(document.querySelector(".thread-title")!);
    expect(document.querySelector(".thread-rename")).toBeNull();
  });

  it("asks about a brief in a normal editable new chat and never auto-sends", async () => {
    const app = briefingApp();
    await app.openBriefings();
    fireEvent.click(screen.getByRole("button", { name: labels.briefingAskAbout }));
    const editor = await screen.findByRole("textbox", { name: labels.talkToArca }) as HTMLTextAreaElement;
    expect(editor.value).toContain("---");
    expect(editor.value).toContain("> Morning brief: **deadline tomorrow**.");
    // The draft is editable, and nothing went out on its own.
    fireEvent.change(editor, { target: { value: `What changed?\n${editor.value}` } });
    expect(editor.value.startsWith("What changed?")).toBe(true);
    expect(app.sendChatMessage).not.toHaveBeenCalled();
    expect(app.readChatThread).toHaveBeenCalledTimes(1);
    // The new chat is an ordinary thread: sending goes through the normal path.
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await vi.waitFor(() => expect(app.sendChatMessage).toHaveBeenCalledTimes(1));
    expect(app.sendChatMessage.mock.calls[0]?.[0]).not.toBe("arca-briefings");
  });

  it("refreshes the open briefing thread on the briefing chat-event without reopening", async () => {
    const app = briefingApp();
    await app.openBriefings();
    const readsAfterOpen = app.readChatThread.mock.calls.length;
    app.commitBrief("Deadline nudge: submit today.");
    app.notifyThread();
    expect(await screen.findByText("Deadline nudge: submit today.", { exact: false })).toBeTruthy();
    expect(app.readChatThread.mock.calls.length).toBeGreaterThan(readsAfterOpen);
    // The thread list refreshed too.
    expect(app.listChatThreads.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("empties the open briefing view when the muted clear event arrives", async () => {
    const app = briefingApp();
    await app.openBriefings();
    app.clearBriefs();
    app.notifyThread();
    await vi.waitFor(() => expect(screen.queryByRole("article")).toBeNull());
    expect(screen.queryByText("Morning brief:", { exact: false })).toBeNull();
    // The reserved thread stays open in the list; a new brief will reappear here.
    expect(screen.getByRole("button", { name: "Briefings" })).toBeTruthy();
  });
});
