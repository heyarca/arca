import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-03T12:00:00Z";
const user = (id: string, runId: string, markdown: string, delivery?: "queued") => ({ id, runId, role: "user" as const, markdown, createdAt: at, ...(delivery ? { delivery } : {}) });

it("copies a whole reply and forks the conversation from it into a new thread", async () => {
  const thread: ChatThread = { id: "t", title: "Plan", status: "completed", createdAt: at, updatedAt: at, messages: [
    user("q", "r1", "Draft the plan"), { id: "a", runId: "r1", role: "assistant", markdown: "Step one.\n\n```ts\nlet x = 1;\n```", createdAt: at }] };
  const forked: ChatThread = { id: "f", title: "Plan fork", status: "idle", createdAt: at, updatedAt: at, messages: [thread.messages[0]!] };
  const copyMarkdownCode = vi.fn(async () => {});
  const forkChatThread = vi.fn(async () => ({ id: "f" }));
  render(<Chat data={fixtureData({ copyMarkdownCode, forkChatThread, listChatThreads: async () => [thread],
    readChatThread: async (id) => structuredClone(id === "f" ? forked : thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Plan" }));
  await screen.findByText("Step one.");
  const reply = screen.getAllByRole("group", { name: labels.messageActions }).at(-1)!;
  fireEvent.click(within(reply).getByRole("button", { name: labels.copyMessage }));
  await waitFor(() => expect(copyMarkdownCode).toHaveBeenCalledWith("Step one.\n\n```ts\nlet x = 1;\n```"));
  fireEvent.click(within(reply).getByRole("button", { name: labels.forkFromHere }));
  await waitFor(() => expect(forkChatThread).toHaveBeenCalledWith("t", "r1"));
  await waitFor(() => expect(document.querySelector("[data-thread-id=\"f\"]")).toBeTruthy());
});

it("resumes a paused queue, sends a queued message now, reorders it, and force-stops a turn that ignored Stop", async () => {
  const thread: ChatThread = { id: "t", title: "Busy", status: "running", activeRunId: "r1", createdAt: at, updatedAt: at,
    queueHeld: true, queuedRuns: ["q1", "q2"], stopUnresponsive: "r1", messages: [
      user("m0", "r1", "Start"), user("m1", "q1", "First later", "queued"), user("m2", "q2", "Second later", "queued")] };
  const updateQueued = vi.fn(async () => {});
  const resumeChatQueue = vi.fn(async () => {});
  const forceStopChatRun = vi.fn(async () => ({ outcome: "killed" as const, sharedWithThreadIds: [] }));
  render(<Chat data={fixtureData({ updateQueued, resumeChatQueue, forceStopChatRun, listChatThreads: async () => [thread],
    readChatThread: async () => structuredClone(thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Busy" }));
  await screen.findByText("Second later");
  fireEvent.click(screen.getByRole("button", { name: labels.queueResume }));
  await waitFor(() => expect(resumeChatQueue).toHaveBeenCalledWith("t"));
  const second = within(screen.getAllByRole("group", { name: labels.queueBadge })[1]!);
  fireEvent.click(second.getByRole("button", { name: labels.queueSendNow }));
  await waitFor(() => expect(updateQueued).toHaveBeenCalledTimes(1));
  await waitFor(() => expect((second.getByRole("button", { name: labels.queueMoveUp }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(second.getByRole("button", { name: labels.queueMoveUp }));
  await waitFor(() => expect(updateQueued.mock.calls).toEqual([
    ["t", "q2", { type: "send_now" }], ["t", "q2", { type: "reorder", before: "q1" }]]));
  fireEvent.click(screen.getByRole("button", { name: labels.forceStop }));
  expect(forceStopChatRun).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: labels.forceStop }));
  await waitFor(() => expect(forceStopChatRun).toHaveBeenCalledWith("t", "r1"));
});
