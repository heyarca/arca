import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { chatAsText } from "../data/chatText";
import type { ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const t = (key: keyof typeof labels) => labels[key];
const at = "2026-12-04T09:00:00Z";
const chat = {
  id: "a".repeat(64), title: "Release notes", createdAt: at, updatedAt: at,
  messages: [
    { id: "1", role: "user", markdown: "Draft the notes.", createdAt: at },
    { id: "2", role: "assistant", markdown: "Here is a draft.\n\n```arca-choice\n{\"question\":\"Ship it?\"}\n```", createdAt: at },
    { id: "3", role: "user", markdown: "Two asks are still open.", createdAt: at, sender: "arca" },
    { id: "4", role: "user", markdown: "", createdAt: at },
    { id: "5", role: "user", markdown: "Check every link.", createdAt: at, handedOff: true },
  ],
} as ChatThread;

it("writes a chat as text: the title, then who said what, without Arca's own blocks", () => {
  expect(chatAsText(chat, t)).toBe("# Release notes\n\n**Me:** Draft the notes.\n\n**Arca:** Here is a draft.\n\n**Arca:** Two asks are still open.\n\n**Arca:** Check every link.\n\n— From Arca");
  const long = { ...chat, messages: [{ ...chat.messages[0]!, markdown: "x".repeat(200_000) }] };
  expect(chatAsText(long, t)).toHaveLength(100_000);
});

async function openMenu(extra: Partial<DesktopData>) {
  render(<App data={fixtureData({ listChatThreads: async () => [{ ...chat, messages: [] }], readChatThread: async () => chat,
    manageChatThread: async () => {}, ...extra })} />);
  fireEvent.contextMenu(await screen.findByRole("button", { name: "Release notes" }));
}

it("copies and shares a whole chat from its own menu", async () => {
  const copy = vi.fn(async () => {});
  const share = vi.fn(async () => {});
  await openMenu({ copyMarkdownCode: copy, shareText: share });
  fireEvent.click(screen.getByRole("menuitem", { name: labels.threadCopyText }));
  await waitFor(() => expect(copy).toHaveBeenCalledWith(expect.stringContaining("Here is a draft.")));
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  fireEvent.contextMenu(screen.getByRole("button", { name: "Release notes" }));
  fireEvent.click(screen.getByRole("menuitem", { name: labels.threadShareText }));
  await waitFor(() => expect(share).toHaveBeenCalledWith(expect.stringContaining("# Release notes")));
});

it("says so when the chat cannot be read, and lets the person try again", async () => {
  const read = vi.fn().mockRejectedValueOnce(new Error("engine starting")).mockResolvedValue(chat);
  const copy = vi.fn(async () => {});
  await openMenu({ readChatThread: read, copyMarkdownCode: copy });
  // The macOS share menu is offered only where the shell has one.
  expect(screen.queryByRole("menuitem", { name: labels.threadShareText })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: labels.threadCopyText }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.threadTextFailed);
  expect(copy).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("menuitem", { name: labels.threadCopyText }));
  await waitFor(() => expect(copy).toHaveBeenCalledOnce());
});

it.each([
  ["threadCopyText", { copyMarkdownCode: async () => { throw new Error("denied"); } }, "clipboardUnavailable"],
  ["threadShareText", { shareText: async () => { throw new Error("too long"); } }, "recordingToolsShareFailed"],
] as const)("tells a chat that was read but not handed over apart from one that was not (%s)", async (item, refused, why) => {
  await openMenu(refused);
  fireEvent.click(screen.getByRole("menuitem", { name: labels[item] }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels[why]);
});
