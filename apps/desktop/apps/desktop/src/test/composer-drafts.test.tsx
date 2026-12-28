import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { Composer } from "../components/Composer";
import { stepRecall } from "../data/promptDrafts";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { App } from "../App";
import { fixtureData } from "./fixtures";
import { newChatInProject } from "./sidebar";

const labels = catalogs.en;
const at = "2026-12-03T12:00:00Z";
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });

it("walks earlier prompts with the arrow keys and returns to the draft that was being typed", () => {
  const history = ["first", "second"];
  const back = stepRecall(history, null, "typing", "back")!;
  expect(back.text).toBe("second");
  const older = stepRecall(history, back.position, back.text, "back")!;
  expect(older.text).toBe("first");
  expect(stepRecall(history, older.position, older.text, "back")).toBeNull();
  const forward = stepRecall(history, older.position, older.text, "forward")!;
  expect(forward.text).toBe("second");
  expect(stepRecall(history, forward.position, forward.text, "forward")).toEqual({ text: "typing", position: null });
  expect(stepRecall(history, null, "typing", "forward")).toBeNull();
  render(<Composer onSend={() => {}} history={history} />);
  fireEvent.keyDown(field(), { key: "ArrowUp" });
  expect(field().value).toBe("second");
  fireEvent.keyDown(field(), { key: "ArrowUp" });
  expect(field().value).toBe("first");
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(field().value).toBe("");
});

it("leaves ArrowUp alone while the draft has several lines, and sets a draft aside with ⌘S", () => {
  const stash = vi.fn();
  render(<Composer onSend={() => {}} history={["old"]} onStash={stash} />);
  fireEvent.input(field(), { target: { value: "line one\nline two" } });
  field().setSelectionRange(field().value.length, field().value.length);
  fireEvent.keyDown(field(), { key: "ArrowUp" });
  expect(field().value).toBe("line one\nline two");
  fireEvent.keyDown(field(), { key: "s", metaKey: true });
  expect(stash).toHaveBeenCalledWith("line one\nline two");
  expect(field().value).toBe("");
});

it("keeps an unsent draft across a reload, and Plan mode sends the plan flag and offers Run this plan", async () => {
  const thread: ChatThread = { id: "t", title: "Planning", status: "completed", createdAt: at, updatedAt: at,
    interactionMode: "plan", plan: { id: "plan-1", runId: "r1", markdown: "# Plan\n1. Do it" },
    messages: [{ id: "m0", runId: "r1", role: "user", markdown: "Plan the move", createdAt: at }, { id: "m1", runId: "r1", role: "assistant", markdown: "Here is a plan.", createdAt: at }] };
  const sendChatMessage = vi.fn(async (_id: string, _text: string, onDelta: (d: string) => void) => {
    onDelta("ok"); return { id: "x", role: "assistant" as const, markdown: "ok", createdAt: at };
  });
  const first = render(<Chat data={fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread), sendChatMessage })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Planning" }));
  await screen.findByText("Here is a plan.");
  expect(screen.getByRole("button", { name: labels.planMode }).getAttribute("aria-pressed")).toBe("true");
  fireEvent.input(field(), { target: { value: "half-written thought" } });
  first.unmount();
  render(<Chat data={fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread), sendChatMessage })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Planning" }));
  await waitFor(() => expect(field().value).toBe("half-written thought"));
  fireEvent.click(screen.getByRole("button", { name: labels.planRun }));
  await waitFor(() => expect(sendChatMessage).toHaveBeenCalled());
  const call = sendChatMessage.mock.calls[0]! as unknown[];
  expect(call[1]).toBe("PLEASE IMPLEMENT THIS PLAN:\n# Plan\n1. Do it");
  expect(call[3]).toMatchObject({ interactionMode: "default", sourcePlanId: "plan-1" });
});

it("keeps Plan mode on when a new chat switches between folder and worktree", async () => {
  const created: Record<string, unknown>[] = [];
  render(<App data={fixtureData({
    listProjects: async () => [{ id: "a", title: "Alpha", workspaceRoot: "/a", canWorktree: true }],
    createChatThread: async (selection) => { created.push(selection as Record<string, unknown>); return { id: "n1", title: "x", createdAt: at, updatedAt: at, messages: [] }; },
  })} />);
  await newChatInProject("Alpha");
  // Off, it waits in the plus menu; on, the composer says so and a click turns it off again.
  const plan = () => screen.queryByRole("button", { name: labels.planMode });
  const turnOn = () => {
    fireEvent.click(screen.getByRole("button", { name: labels.attachMenu }));
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: new RegExp(`^${labels.planMode}`), checked: false }));
  };
  expect(plan()).toBeNull();
  turnOn();
  fireEvent.click(plan()!);
  expect(plan()).toBeNull();
  turnOn();
  fireEvent.click(screen.getByRole("radio", { name: labels.runInWorktree }));
  await waitFor(() => expect(screen.getByRole("radio", { name: labels.runInWorktree, checked: true })).toBeTruthy());
  expect(plan()?.getAttribute("aria-pressed")).toBe("true");
  fireEvent.input(field(), { target: { value: "plan the migration" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  await waitFor(() => expect(created.length).toBe(1));
  expect(created[0]).toMatchObject({ workspace: "worktree", interactionMode: "plan" });
});
