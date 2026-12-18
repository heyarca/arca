import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { readChatChoice } from "../data/chatChoice";
import { queueSeparateTask } from "../data/followUp";
import { Chat } from "../screens/Chat";
import { fixtureData } from "./fixtures";
import type { ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const fence = String.fromCharCode(96).repeat(3);
const structured = (data: object) => [fence + "arca-choice", JSON.stringify(data), fence].join("\n");

it("prefers the structured card and preserves preceding Markdown", () => {
  const before = "**Ideas**\n\nWhich other draft?\n\n1. A\n2. B";
  const card = { kind: "choices", title: "Which plan?", options: [{ label: "Daily", icon: "📅", recommended: true }, { label: "Weekly" }, { label: "Monthly" }] };
  expect(readChatChoice(before + "\n\n" + structured(card), true)).toMatchObject({
    markdown: before, card: { ...card, options: [{ reply: "Daily" }, { reply: "Weekly" }, { reply: "Monthly" }] },
  });
  expect(readChatChoice(structured(card), false)).toEqual({ markdown: "" });
});

it("uses a trailing numbered or bulleted decision and leaves task lists and examples as Markdown", () => {
  for (const markdown of [
    "Which plan should we pick?\n\n1. **Daily** (recommended)\n2. Weekly\n3. Monthly",
    "Here are the options:\n\n- Daily (recommended)\n- Weekly\n- Monthly",
  ]) {
    const result = readChatChoice(markdown, true);
    expect(result?.card).toMatchObject({ kind: "choices", options: [{ label: "Daily", recommended: true }, { label: "Weekly" }, { label: "Monthly" }] });
  }
  expect(readChatChoice("I ran these commands:\n\n1. Compile\n2. Test", true)).toBeNull();
  expect(readChatChoice("Which items?\n\n- [x] Done\n- [ ] Pending", true)).toBeNull();
  expect(readChatChoice(fence + "text\nWhich plan?\n1. Example\n2. Example\n" + fence, true)).toBeNull();
  expect(readChatChoice(structured({ kind: "choices", title: "Malformed", options: [] }), true)).toBeNull();
});

it("submits a choice and a recommended action as user replies without attaching the open draft", async () => {
  const at = "2026-11-30T12:00:00Z";
  const choices = structured({ kind: "choices", title: "Which plan?", options: [
    { label: "Daily", recommended: true, reply: "Use the daily plan." }, { label: "Weekly" }, { label: "Monthly" },
  ] });
  const action = structured({ kind: "action", label: "Draft the checklist", reply: "Please draft the checklist." });
  const thread: ChatThread = { id: "plans", title: "Plans", createdAt: at, updatedAt: at, messages: [
    { id: "options", role: "assistant", markdown: choices, createdAt: at },
  ] };
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _delta, _sel, _act, accepted, id) => {
    thread.messages.push({ id: id!, role: "user", markdown: text, createdAt: at });
    accepted?.();
    const reply = { id: "reply" + id, role: "assistant", markdown: text.includes("daily") ? action : "Done.", createdAt: at } as const;
    thread.messages.push(reply);
    return reply;
  });
  render(<Chat data={fixtureData({ sendChatMessage, listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
  const card = await screen.findByRole("region", { name: "Which plan?" });
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.input(editor, { target: { value: "Unrelated draft" } });
  expect(within(card).getAllByRole("button")).toHaveLength(3);
  fireEvent.click(within(card).getByRole("button", { name: /Daily/ }));
  const recommendation = await screen.findByRole("region", { name: labels.chatRecommendedAction });
  fireEvent.click(within(recommendation).getByRole("button", { name: "Draft the checklist" }));
  await screen.findByText("Done.");
  expect(sendChatMessage.mock.calls.map(call => [call[1], call[7]])).toEqual([
    ["Use the daily plan.", undefined], ["Please draft the checklist.", undefined],
  ]);
  expect(editor.value).toBe("Unrelated draft");
});

it("queues distinct topics after a minute while keeping short replies and corrections with the active work", () => {
  const at = new Date(0).toISOString();
  const previous = "Review the chat composer and model picker";
  expect(queueSeparateTask("New task: summarize the budget", previous, at, 59_999)).toBe(false);
  expect(queueSeparateTask("New task: summarize the budget", previous, at, 60_000)).toBe(true);
  expect(queueSeparateTask("Could you summarize October expenses?", previous, at, 60_000)).toBe(true);
  expect(queueSeparateTask("Could you add a keyboard shortcut to the composer?", previous, at, 60_000)).toBe(false);
  expect(queueSeparateTask("wussup", previous, at, 60_000)).toBe(false);
  expect(queueSeparateTask("Use dark instead", previous, at, 60_000)).toBe(false);
});
