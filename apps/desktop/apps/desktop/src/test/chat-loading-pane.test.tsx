import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatThread } from "../data/contract";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const thread: ChatThread = { id: "a", title: "Loading target", createdAt: at, updatedAt: at,
  messages: [{ id: "a1", role: "assistant", markdown: "Loaded body", createdAt: at }] };

it("holds the transcript space while a conversation loads, without the welcome flash", async () => {
  let done!: (value: ChatThread) => void;
  const pending = new Promise<ChatThread>((resolve) => { done = resolve; });
  const data = fixtureData({
    listChatThreads: async () => [thread],
    readChatThread: async (id: string) => id === "a" ? pending : thread,
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  // Cold start: no conversation open yet, so the welcome is the real screen.
  expect(await screen.findByText(labels.chatWelcomeDetail)).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Loading target" }));
  // While loading: no welcome, no article, and a status filler holding the space.
  expect(screen.queryByText(labels.chatWelcomeDetail)).toBeNull();
  expect(screen.queryByRole("article")).toBeNull();
  expect(screen.getByRole("status", { name: labels.loading })).toBeTruthy();
  // The composer stays mounted below the filler.
  expect(screen.getByRole("textbox", { name: labels.talkToArca })).toBeTruthy();
  await act(async () => { done(thread); });
  expect(await screen.findByText("Loaded body")).toBeTruthy();
  expect(screen.queryByRole("status", { name: labels.loading })).toBeNull();
});

it("shows saved history through startup and keeps it visible if the live read fails", async () => {
  let fail!: () => void;
  const pending = new Promise<ChatThread>((_, reject) => { fail = () => reject(new Error("startup timed out")); });
  const data = fixtureData({
    listChatThreads: async () => [{ ...thread, messages: [] }],
    readSavedChatThread: async () => thread,
    readChatThread: () => pending,
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Loading target" }));
  expect(await screen.findByText("Loaded body")).toBeTruthy();
  expect(screen.getByText(labels.chatEngineStarting)).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.send })).toHaveProperty("disabled", true);

  await act(async () => { fail(); });
  expect(screen.getByText("Loaded body")).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.tryAgain })).toBeTruthy();
  expect(screen.queryByText(labels.chatEngineStarting)).toBeNull();
});

it("keeps a listed active turn busy until the live thread loads", async () => {
  let finish!: (value: ChatThread) => void;
  const pending = new Promise<ChatThread>((resolve) => { finish = resolve; });
  const data = fixtureData({
    listChatThreads: async () => [{ ...thread, status: "running", messages: [] }],
    readSavedChatThread: async () => thread,
    readChatThread: () => pending,
    sendFollowUp: vi.fn(),
    stopChatRun: vi.fn(),
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Loading target" }));
  expect(await screen.findByText("Loaded body")).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.chatStopTask })).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.send })).toHaveProperty("disabled", true);

  await act(async () => { finish({ ...thread, status: "completed" }); });
  expect(screen.queryByRole("button", { name: labels.chatStopTask })).toBeNull();
});
