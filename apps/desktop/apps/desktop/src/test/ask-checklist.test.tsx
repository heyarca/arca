import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../App";
import type { AskAction, ChatAsk, ChatThread } from "../data/contract";
import labels from "../strings/en.json";
import { fixtureData, startOnAgent } from "./fixtures";

const thread: ChatThread = { id: "t".repeat(64), title: "Files", createdAt: "", updatedAt: "",
  messages: [{ id: "u", role: "user", markdown: "Please create a.txt and b.txt", createdAt: "2026-12-04T12:00:00Z" }] };
const ask = (id: string, action: string, extra: Partial<ChatAsk> = {}): ChatAsk => ({
  id, threadId: thread.id, messageId: "u", action, doneWhen: "", quote: action, state: "open",
  evidence: null, reason: null, missing: null, dueLocalDate: null, createdAt: 1, overdue: false, ...extra,
});

beforeEach(startOnAgent);
afterEach(() => { vi.useRealTimers(); });

async function open(asks: ChatAsk[]) {
  let openThread!: (id: string) => void;
  const actOnAsk = vi.fn<(thread: string, ask: string, action: AskAction) => Promise<{ asks: ChatAsk[] }>>(async () => ({ asks }));
  render(<App data={fixtureData({
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: cb => { openThread = cb; return () => {}; }, onQuestionsChanged: () => () => {} },
    listChatThreads: async () => [thread], readChatThread: async () => ({ ...thread, asks }), actOnAsk,
  })} />);
  await act(() => openThread(thread.id));
  await screen.findByText("Please create a.txt and b.txt");
  return actOnAsk;
}

it("shows the chat's asks with their states and sends done, edit and an undoable drop to the daemon", async () => {
  const actOnAsk = await open([
    ask("a", "Create a.txt", { state: "kept", evidence: "a.txt created" }),
    ask("b", "Create b.txt", { missing: "b.txt is missing" }),
    ask("c", "Add a README", { state: "deferred", reason: "needs the project name" }),
  ]);
  const summary = await screen.findByRole("button", { name: "3 asks · 1 done" });
  fireEvent.click(summary);
  const list = within(screen.getByRole("region", { name: "3 asks · 1 done" }));
  expect(list.getByRole("img", { name: labels.askStateKept })).toBeTruthy();
  expect(list.getByRole("img", { name: labels.askStateDeferred })).toBeTruthy();
  expect(list.getByText("Evidence: a.txt created")).toBeTruthy();
  expect(list.getByText("Missing: b.txt is missing")).toBeTruthy();
  expect(list.getByText("Why it waits: needs the project name")).toBeTruthy();
  // A kept ask offers no actions; the two others do.
  expect(list.getAllByRole("button", { name: labels.askDone })).toHaveLength(2);

  fireEvent.click(list.getAllByRole("button", { name: labels.askDone })[0]!);
  await act(async () => {});
  expect(actOnAsk).toHaveBeenLastCalledWith(thread.id, "b", { action: "done" });

  fireEvent.click(list.getAllByRole("button", { name: labels.askEdit })[1]!);
  fireEvent.change(list.getByLabelText(labels.askEditLabel), { target: { value: "  Add a short README  " } });
  fireEvent.click(list.getByRole("button", { name: labels.askSave }));
  await act(async () => {});
  expect(actOnAsk).toHaveBeenLastCalledWith(thread.id, "c", { action: "edit", text: "Add a short README" });

  vi.useFakeTimers();
  const calls = actOnAsk.mock.calls.length;
  fireEvent.click(list.getAllByRole("button", { name: labels.askDrop })[0]!);
  expect(screen.getByText("Dropped “Create b.txt”.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.askUndo }));
  await act(async () => { vi.advanceTimersByTime(6000); });
  expect(actOnAsk).toHaveBeenCalledTimes(calls);
  expect(list.getByText("Create b.txt")).toBeTruthy();

  fireEvent.click(list.getAllByRole("button", { name: labels.askDrop })[0]!);
  await act(async () => { vi.advanceTimersByTime(5000); });
  expect(actOnAsk).toHaveBeenLastCalledWith(thread.id, "b", { action: "drop" });
});

it("marks Arca's own follow-up so it never reads as the person's message", async () => {
  let openThread!: (id: string) => void;
  render(<App data={fixtureData({
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: cb => { openThread = cb; return () => {}; }, onQuestionsChanged: () => () => {} },
    listChatThreads: async () => [thread],
    readChatThread: async () => ({ ...thread, messages: [...thread.messages,
      { id: "f", role: "user", sender: "arca", markdown: "Some requests are not finished yet:\n\n> create b.txt", createdAt: "2026-12-04T12:05:00Z" }] }),
  })} />);
  await act(() => openThread(thread.id));
  expect(await screen.findByText(labels.askFollowUpSent)).toBeTruthy();
  expect(screen.queryByRole("button", { name: /asks ·/ })).toBeNull();
});

it("lists Arca's open asks in Quests and opens their chat", async () => {
  const readChatThread = vi.fn(async (id: string) => ({ ...thread, id }));
  render(<App data={fixtureData({
    memoryIndex: async () => ({ ownerId: "me", entries: [], decisions: [], promises: [] }),
    memorySearch: async () => ({ claims: [] }),
    listChatThreads: async () => [thread], readChatThread,
    listOpenAsks: async () => [ask("late", "Send the report", { overdue: true, dueLocalDate: "2026-12-01" }), ask("b", "Create b.txt")],
  })} />);
  fireEvent.click(screen.getByRole("button", { name: labels.questShow }));
  const panel = within(screen.getByRole("region", { name: labels.quests }));
  const section = within((await panel.findByRole("heading", { name: labels.questAsks })).closest("section")!);
  expect(section.getAllByRole("button").map(row => row.querySelector(".quest-item-title")?.textContent)).toEqual(["Send the report", "Create b.txt"]);
  expect(section.getByText(labels.memoryOverdue)).toBeTruthy();
  fireEvent.click(section.getByRole("button", { name: /Create b.txt/ }));
  expect(await screen.findByText("Please create a.txt and b.txt")).toBeTruthy();
  expect(readChatThread).toHaveBeenCalledWith(thread.id);
});
