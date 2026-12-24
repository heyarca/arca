import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatThread } from "../data/contract";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const threadA: ChatThread = { id: "a", title: "First chat", createdAt: at, updatedAt: at,
  messages: [{ id: "a1", role: "assistant", markdown: "First conversation body", createdAt: at }] };
const threadB: ChatThread = { id: "b", title: "Second chat", createdAt: at, updatedAt: at,
  messages: [{ id: "b1", role: "assistant", markdown: "Second conversation body", createdAt: at }] };

function deferred<T>() { let done!: (value: T) => void; const promise = new Promise<T>((resolve) => { done = resolve; }); return { promise, done }; }

it("keeps the conversation painted while the next thread loads, with no welcome flash", async () => {
  const second = deferred<ChatThread>();
  const readChatThread = vi.fn(async (id: string) => {
    if (id === "a") return threadA;
    if (id === "b") return second.promise;
    throw new Error("unknown thread");
  });
  const data = fixtureData({
    listChatThreads: async () => [threadA, threadB],
    readChatThread,
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "First chat" }));
  expect(await screen.findByText("First conversation body")).toBeTruthy();
  // Switch to the second thread whose read is still pending: the old conversation
  // stays painted and the welcome screen never flashes.
  fireEvent.click(screen.getByRole("button", { name: "Second chat" }));
  expect(screen.getByText("First conversation body")).toBeTruthy();
  expect(screen.queryByText(labels.chatWelcomeDetail)).toBeNull();
  await act(async () => { second.done(threadB); });
  expect(await screen.findByText("Second conversation body")).toBeTruthy();
  expect(screen.queryByText("First conversation body")).toBeNull();
});

it("disables the painted thread's choices until the selected thread loads", async () => {
  const second = deferred<ChatThread>();
  const choice = { ...threadA, messages: [{ ...threadA.messages[0]!, markdown: '```arca-choice\n{"kind":"choices","title":"Choose","options":[{"label":"Yes"},{"label":"No"}]}\n```' }] };
  const sendChatMessage = vi.fn();
  const data = fixtureData({ listChatThreads: async () => [choice, threadB], readChatThread: async (id) => id === "a" ? choice : second.promise, sendChatMessage });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "First chat" }));
  const button = await screen.findByRole<HTMLButtonElement>("button", { name: "Yes" });
  fireEvent.click(screen.getByRole("button", { name: "Second chat" }));
  expect(button.disabled).toBe(true);
  fireEvent.click(button);
  expect(sendChatMessage).not.toHaveBeenCalled();
  expect(button.closest("[inert]")).not.toBeNull();
  await act(async () => { second.done(threadB); });
  expect(await screen.findByText("Second conversation body")).toBeTruthy();
});

it("still shows the welcome screen for a new chat", async () => {
  const data = fixtureData({
    listChatThreads: async () => [threadA, threadB],
    readChatThread: async (id: string) => id === "a" ? threadA : threadB,
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "First chat" }));
  await screen.findByText("First conversation body");
  fireEvent.click(screen.getByRole("button", { name: labels.newChat }));
  expect(screen.queryByRole("article")).toBeNull();
  expect(await screen.findByText(labels.chatWelcomeDetail)).toBeTruthy();
});

it("keeps showing the welcome for a loaded conversation with no messages", async () => {
  const empty: ChatThread = { id: "e", title: "Empty chat", createdAt: at, updatedAt: at, messages: [] };
  const data = fixtureData({
    listChatThreads: async () => [threadA, empty],
    readChatThread: async (id: string) => id === "a" ? threadA : empty,
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "First chat" }));
  await screen.findByText("First conversation body");
  fireEvent.click(screen.getByRole("button", { name: "Empty chat" }));
  // The previous conversation stays painted during the load; the welcome lands
  // once the empty thread resolves.
  expect(await screen.findByText(labels.chatWelcomeDetail)).toBeTruthy();
  expect(screen.queryByRole("article")).toBeNull();
});
