import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const threads = [
  { id: "one", title: "Project notes", messages: [{ id: "m1", role: "assistant" as const, markdown: "Recorded decisions", createdAt: "2026-11-26T13:08:00Z" }] },
  { id: "two", title: "Weekend plan", messages: [] },
];

it("keeps the Swift welcome and history structure while chat sending is unavailable", async () => {
  const onRecord = vi.fn();
  render(<LanguageProvider><Chat data={fixtureData()} onRecord={onRecord} /></LanguageProvider>);
  expect(await screen.findByText(labels.emptyChats)).toBeTruthy();
  expect(screen.getByRole("region", { name: labels.recentChats })).toBeTruthy();
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  expect(editor.disabled).toBe(true);
  expect(screen.getByText(labels.chatSendUnavailable)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.chatRecordHint }));
  expect(onRecord).toHaveBeenCalledTimes(1);
});

it("searches actual history and returns from a thread to the welcome view", async () => {
  render(<LanguageProvider><Chat data={fixtureData({ listChatThreads: async () => threads })} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Project notes" }));
  expect(within(screen.getByRole("article")).getByText("Recorded decisions")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.searchChats }));
  fireEvent.change(screen.getByRole("searchbox", { name: labels.searchChatsPlaceholder }), { target: { value: "weekend" } });
  expect(screen.queryByRole("button", { name: "Project notes" })).toBeNull();
  expect(screen.getByRole("button", { name: "Weekend plan" })).toBeTruthy();
  fireEvent.click(within(screen.getByRole("region", { name: labels.recentChats })).getByRole("button", { name: labels.newChat }));
  expect(screen.queryByRole("article")).toBeNull();
  expect(await screen.findByRole("button", { name: "Project notes" })).toBeTruthy();
});

it("shows the welcome instead of a blank transcript for an empty saved conversation", async () => {
  render(<LanguageProvider><Chat data={fixtureData({ listChatThreads: async () => threads })} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Weekend plan" }));
  expect(screen.queryByRole("article")).toBeNull();
  expect(screen.getByRole("button", { name: labels.chatRecordHint })).toBeTruthy();
});
