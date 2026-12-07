import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-03T12:00:00Z";
const user = (id: string, runId: string, markdown: string, delivery?: "queued") => ({ id, runId, role: "user" as const, markdown, createdAt: at, ...(delivery ? { delivery } : {}) });

it("keeps Copy with the reaction under a delivered user bubble", async () => {
  const thread: ChatThread = { id: "t", title: "Status check", status: "idle", createdAt: at, updatedAt: at, messages: [user("q", "r", "status")] };
  const copyMarkdownCode = vi.fn(async () => {});
  render(<Chat data={fixtureData({ copyMarkdownCode, listChatThreads: async () => [thread], readChatThread: async () => thread })} />);
  fireEvent.click(await screen.findByRole("button", { name: thread.title }));
  const row = (await screen.findByText("status")).closest("li")!;
  const actions = within(row).getByRole("group", { name: labels.messageActions });
  const badge = within(row).getByRole("img", { name: labels.chatReacted.replace("{reaction}", labels.reactionEyes) });
  const footer = row.querySelector(".chat-bubble")!.nextElementSibling;
  expect(footer?.contains(badge)).toBe(true);
  expect(footer?.contains(actions)).toBe(true);
  fireEvent.click(within(actions).getByRole("button", { name: labels.copyMessage }));
  expect(copyMarkdownCode).toHaveBeenCalledExactlyOnceWith("status");
});

it("copies a whole reply and forks the conversation from it into a new thread", async () => {
  const thread: ChatThread = { id: "t", title: "Roadmap", status: "completed", createdAt: at, updatedAt: at, messages: [
    user("q", "r1", "Draft the plan"), { id: "a", runId: "r1", role: "assistant", markdown: "Step one.\n\n```ts\nlet x = 1;\n```", createdAt: at }] };
  const forked: ChatThread = { id: "f", title: "Roadmap fork", status: "idle", createdAt: at, updatedAt: at, messages: [thread.messages[0]!] };
  const copyMarkdownCode = vi.fn(async () => {});
  const forkChatThread = vi.fn(async () => ({ id: "f" }));
  render(<Chat data={fixtureData({ copyMarkdownCode, forkChatThread, listChatThreads: async () => [thread],
    readChatThread: async (id) => structuredClone(id === "f" ? forked : thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Roadmap" }));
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

it("shows the provider's busiest usage window and the context fill only when they are worth a glance, and says when a limit frees up", async () => {
  const reset = new Date(Date.now() + 3 * 3600_000).toISOString();
  const thread: ChatThread = { id: "t", title: "Heavy", status: "failed", provider: "codex", createdAt: at, updatedAt: at,
    contextUsage: { usedTokens: 90_000, maxTokens: 100_000, autoCompact: false }, limitHit: { runId: "r1", message: "Weekly limit", resetAt: reset },
    messages: [user("m0", "r1", "Go")] };
  const provider = { id: "codex", name: "Codex", available: true, authStatus: "authenticated" as const, accessModes: ["full-access"], models: [],
    usageWindows: [{ id: "five", label: "5h", usedPercent: 20 }, { id: "week", label: "Weekly", usedPercent: 93, resetsAt: reset }] };
  const quiet = { ...provider, usageWindows: [{ id: "five", label: "5h", usedPercent: 20 }] };
  const { unmount } = render(<Chat data={fixtureData({ listChatProviders: async () => [provider], listChatThreads: async () => [thread],
    readChatThread: async () => structuredClone({ ...thread, contextUsage: { usedTokens: 10, maxTokens: 100_000 } }) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Heavy" }));
  expect(await screen.findByText("Weekly 93% used")).toBeTruthy();
  expect(screen.queryByText(/^Context/)).toBeNull();
  expect(screen.queryByText("5h 20% used")).toBeNull();
  expect(screen.getByRole("alert").textContent).toMatch(/hit its usage limit\. It frees up/);
  unmount();
  render(<Chat data={fixtureData({ listChatProviders: async () => [quiet], listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Heavy" }));
  expect(await screen.findByText("Context 90%")).toBeTruthy();
  expect(screen.queryByText(/used$/)).toBeNull();
});

it("quotes selected reply text into the composer, after what was already typed", async () => {
  const thread: ChatThread = { id: "t", title: "Notes", status: "completed", createdAt: at, updatedAt: at,
    messages: [user("q", "r1", "Say something"), { id: "a", runId: "r1", role: "assistant", markdown: "Ship the small version first.", createdAt: at }] };
  render(<Chat data={fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Notes" }));
  const reply = await screen.findByText("Ship the small version first.");
  const field = screen.getByLabelText(labels.talkToArca) as HTMLTextAreaElement;
  fireEvent.input(field, { target: { value: "Why?" } });
  const text = reply.firstChild!;
  const range = document.createRange();
  range.setStart(text, 0);
  range.setEnd(text, 4);
  const selection = window.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  fireEvent.mouseUp(document);
  fireEvent.click(await screen.findByRole("button", { name: labels.quoteReply }));
  await waitFor(() => expect((screen.getByLabelText(labels.talkToArca) as HTMLTextAreaElement).value).toBe("Why?\n\n> Ship\n\n"));
});
