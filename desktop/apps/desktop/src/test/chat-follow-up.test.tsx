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
    else thread.messages = thread.messages.map(m => m.runId === run ? { ...m, markdown: action.text } : m);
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
  enter("Run tests next");
  const queued = within(await screen.findByRole("group", { name: labels.queueBadge }));
  await waitFor(() => expect(editor.value).toBe(""));
  fireEvent.click(queued.getByRole("button", { name: labels.queuedEdit }));
  fireEvent.change(queued.getByRole("textbox"), { target: { value: "Run all tests" } });
  fireEvent.click(queued.getByRole("button", { name: labels.queueSave }));
  await screen.findByText("Run all tests");
  enter("Focus on concurrency", true);
  await screen.findByText(labels.queueSteered);
  await waitFor(() => expect(editor.value).toBe(""));
  expect(sendFollowUp.mock.calls.map(c => c[2])).toEqual([{ type: "queue_after_active" }, { type: "steer_active", targetRunId: "active" }]);
  fireEvent.click(queued.getByRole("button", { name: labels.cancel }));
  await waitFor(() => expect(screen.queryByText("Run all tests")).toBeNull());
  expect(updateQueued.mock.calls).toEqual([["thread", "later", { type: "edit", text: "Run all tests" }], ["thread", "later", { type: "cancel" }]]);
  expect(stopChatRun).not.toHaveBeenCalled();
  expect(editor.value).toBe("");
});
