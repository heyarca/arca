import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatThread } from "../data/contract";
import { setSidebarPrefs } from "../data/sidebarPrefs";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const thread: ChatThread = { id: "a", title: "Loading target", createdAt: at, updatedAt: at,
  messages: [{ id: "a1", role: "assistant", markdown: "Loaded body", createdAt: at }] };

it("welcomes a new person at once, and one with a main chat only when it is really gone", async () => {
  const data = fixtureData({ listChatThreads: () => new Promise(() => {}) });
  const first = render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  expect(await screen.findByText(labels.chatWelcomeDetail)).toBeTruthy();
  first.unmount();
  setSidebarPrefs({ mainThread: "a" });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  expect(screen.getByRole("status", { name: labels.loading })).toBeTruthy();
  expect(screen.queryByText(labels.chatWelcomeDetail)).toBeNull();
  setSidebarPrefs({ mainThread: null });
});

it("holds the transcript space while a conversation loads, without the welcome flash", async () => {
  let done!: (value: ChatThread) => void;
  const pending = new Promise<ChatThread>((resolve) => { done = resolve; });
  const data = fixtureData({
    listChatThreads: async () => [thread],
    readChatThread: async (id: string) => id === "a" ? pending : thread,
    listChatProviders: () => new Promise(() => {}),
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  // Cold start: no conversation open yet, so the welcome is the real screen.
  expect(await screen.findByText(labels.chatWelcomeDetail)).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Loading target" }));
  // While loading: no welcome, no article, and a status filler holding the space.
  expect(screen.queryByText(labels.chatWelcomeDetail)).toBeNull();
  expect(screen.queryByRole("article")).toBeNull();
  expect(screen.getByRole("status", { name: labels.loading })).toBeTruthy();
  // It already says which conversation this is, and claims nothing about models it has not read.
  expect(screen.getByRole("heading", { name: "Loading target" })).toBeTruthy();
  expect(screen.getByRole("button", { name: `${labels.modelPicker}: ${labels.loading}` })).toBeTruthy();
  // The composer stays mounted below the filler.
  expect(screen.getByRole("textbox", { name: labels.talkToArca })).toBeTruthy();
  await act(async () => { done(thread); });
  expect(await screen.findByText("Loaded body")).toBeTruthy();
  expect(screen.queryByRole("status", { name: labels.loading })).toBeNull();
});
