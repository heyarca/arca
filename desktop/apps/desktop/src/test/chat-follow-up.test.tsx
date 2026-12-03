import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import type { ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T12:00:00Z";

it("queues and edits a follow-up, steers the active run, and cancels only the queued run", async () => {
  const thread: ChatThread = { id: "thread", title: "Review", status: "running", activeRunId: "active",
    createdAt: at, updatedAt: at, messages: [{ id: "start", runId: "active", role: "user", markdown: "Review the change", createdAt: at }] };
  const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async (_id, text, mode) => {
    const queued = mode.type === "queue_after_active";
    thread.messages.push({ id: text, runId: queued ? "later" : mode.targetRunId, role: "user", markdown: text,
      createdAt: at, delivery: queued ? "queued" : "steered" });
  });
  const updateQueued = vi.fn<NonNullable<DesktopData["updateQueued"]>>(async (_id, run, action) => {
    if (action.type === "cancel") thread.messages = thread.messages.filter(m => m.runId !== run);
    else if (action.type === "edit") thread.messages = thread.messages.map(m => m.runId === run ? { ...m, markdown: action.text } : m);
  });
  const stopChatRun = vi.fn();
  render(<Chat data={fixtureData({ sendFollowUp, updateQueued, stopChatRun,
    listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Review" }));
  await screen.findByText("Review the change");
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  const enter = (value: string, metaKey = false) => {
    fireEvent.input(editor, { target: { value } });
    fireEvent.keyDown(editor, { key: "Enter", metaKey });
  };
  enter("Run tests next", true);
  const queued = within(await screen.findByRole("group", { name: labels.queueBadge }));
  await waitFor(() => expect(editor.value).toBe(""));
  fireEvent.click(queued.getByRole("button", { name: labels.queuedEdit }));
  fireEvent.change(queued.getByRole("textbox"), { target: { value: "Run all tests" } });
  fireEvent.click(queued.getByRole("button", { name: labels.queueSave }));
  await screen.findByText("Run all tests");
  enter("Focus on concurrency");
  await screen.findByText(labels.queueSteered);
  await waitFor(() => expect(editor.value).toBe(""));
  expect(sendFollowUp.mock.calls.map(c => c[2])).toEqual([{ type: "queue_after_active" }, { type: "steer_active", targetRunId: "active" }]);
  fireEvent.click(queued.getByRole("button", { name: labels.cancel }));
  await waitFor(() => expect(screen.queryByText("Run all tests")).toBeNull());
  expect(updateQueued.mock.calls).toEqual([["thread", "later", { type: "edit", text: "Run all tests" }], ["thread", "later", { type: "cancel" }]]);
  expect(stopChatRun).not.toHaveBeenCalled();
  expect(editor.value).toBe("");
});

it("shows both follow-ups and clears each draft while the first dispatch is still waiting for acknowledgment", async () => {
  const current: ChatThread = { id: "rapid", title: "Rapid", status: "running", activeRunId: "active",
    createdAt: at, updatedAt: at, messages: [{ id: "start", runId: "active", role: "user", markdown: "Review chat", createdAt: at }] };
  let accept!: () => void;
  const first = new Promise<void>(resolve => { accept = resolve; });
  const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async (_id, text, mode, _selection, _files, id) => {
    if (text === "wussup") await first;
    current.messages.push({ id: id!, runId: mode.type === "steer_active" ? mode.targetRunId : "later",
      role: "user", markdown: text, createdAt: at, delivery: mode.type === "steer_active" ? "steered" : "queued" });
  });
  render(<Chat data={fixtureData({ sendFollowUp, listChatThreads: async () => [current], readChatThread: async () => structuredClone(current) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Rapid" }));
  await screen.findByText("Review chat");
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  for (const [value, metaKey] of [["wussup", false], ["Run all tests", true]] as const) {
    fireEvent.input(editor, { target: { value } });
    fireEvent.keyDown(editor, { key: "Enter", metaKey });
    expect(editor.value).toBe("");
    expect(screen.getByText(value)).toBeTruthy();
  }
  await waitFor(() => expect(sendFollowUp).toHaveBeenCalledTimes(1));
  expect(screen.queryByRole("button", { name: labels.queueSendNow })).toBeNull();
  accept();
  await screen.findByText(labels.queueSteered);
  await waitFor(() => expect(sendFollowUp.mock.calls.map(call => call[2]))
    .toEqual([{ type: "steer_active", targetRunId: "active" }, { type: "queue_after_active" }]));
  expect(screen.getAllByText("wussup")).toHaveLength(1);
  expect(editor.value).toBe("");
});

it("recovers a rejected follow-up in its original conversation after switching threads", async () => {
  const first: ChatThread = { id: "first", title: "First conversation", status: "running", activeRunId: "active",
    createdAt: at, updatedAt: at, messages: [{ id: "begin", runId: "active", role: "user", markdown: "First prompt", createdAt: at }] };
  const other: ChatThread = { id: "other", title: "Other conversation", status: "completed",
    createdAt: at, updatedAt: at, messages: [{ id: "other-start", role: "user", markdown: "Other prompt", createdAt: at }] };
  let reject!: (error: Error) => void;
  const sendFollowUp = vi.fn(() => new Promise<void>((_, fail) => { reject = fail; }));
  const readChatThread = vi.fn(async (id: string) => structuredClone(id === first.id ? first : other));
  render(<Chat data={fixtureData({ sendFollowUp, listChatThreads: async () => [first, other], readChatThread })} />);
  fireEvent.click(await screen.findByRole("button", { name: "First conversation" }));
  await screen.findByText("First prompt");
  const editor = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.input(editor(), { target: { value: "Return this draft" } });
  fireEvent.keyDown(editor(), { key: "Enter" });
  expect(editor().value).toBe("");
  await waitFor(() => expect(sendFollowUp).toHaveBeenCalledTimes(1));
  fireEvent.click(screen.getByRole("button", { name: "Other conversation" }));
  await screen.findByText("Other prompt");
  fireEvent.input(editor(), { target: { value: "Keep this draft" } });
  reject(new Error("Network unavailable"));
  await waitFor(() => expect(readChatThread).toHaveBeenLastCalledWith(first.id));
  expect(editor().value).toBe("Keep this draft");
  fireEvent.click(screen.getByRole("button", { name: "First conversation" }));
  await screen.findByText("First prompt");
  expect(editor().value).toBe("Return this draft");
});
