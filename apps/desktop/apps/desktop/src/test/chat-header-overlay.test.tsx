import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatThread } from "../data/contract";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const thread: ChatThread = { id: "a", title: "Overlay chat", createdAt: at, updatedAt: at,
  messages: [{ id: "a1", role: "assistant", markdown: "Transcript body", createdAt: at }] };

it("puts the conversation header inside the scrolling transcript so messages pass behind it", async () => {
  const data = fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => thread });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Overlay chat" }));
  const body = await screen.findByText("Transcript body");
  const transcript = body.closest("article")!;
  const back = screen.getByRole("button", { name: labels.back });
  const header = back.closest("header")!;
  // The header scrolls with the transcript instead of sitting above it as an opaque bar.
  expect(transcript.contains(header)).toBe(true);
  expect(header.textContent).toContain(labels.newChat);
  expect(header.textContent).toContain(labels.product);
});
