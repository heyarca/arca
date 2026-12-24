import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import { catalogs } from "../strings/catalog";
import type { ChatThread } from "../data/contract";
import { fixtureData, startOnAgent } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const chat = (id: string, title: string, more: Partial<ChatThread> = {}): ChatThread => ({ id, title, createdAt: at, updatedAt: at,
  messages: [{ id: `${id}-1`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...more });

it("names Arca above the main chat, and another chat by its title with the way back", async () => {
  startOnAgent();
  const threads = [chat("main", "What is open?", { isMain: true }), chat("site", "Fix the site", { projectId: "p" }), chat("plain", "Weekend plan", { projectId: "scratch" })];
  render(<App data={fixtureData({
    listChatThreads: async () => threads, readChatThread: async (id) => threads.find((thread) => thread.id === id)!,
    listProjects: async () => [{ id: "p", title: "beta-site", workspaceRoot: "/work/beta-site" }], listFiles: async () => ({ entries: [], truncated: false }),
  })} />);
  const header = async (body: string) => {
    const article = (await screen.findByText(body)).closest("article")!;
    // The header scrolls with the transcript instead of sitting above it as an opaque bar.
    return within(article.querySelector("header")!);
  };
  const main = await header("Body of What is open?");
  expect(main.getByRole("heading").textContent).toBe(labels.product);
  expect(main.queryByRole("button", { name: labels.back })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Fix the site" }));
  const site = await header("Body of Fix the site");
  expect(site.getByRole("heading").textContent).toBe("Fix the site");
  expect(site.getByRole("button", { name: labels.fileBrowser })).toBeTruthy();

  // A chat without a project has no folder of the person's to browse.
  fireEvent.click(screen.getByRole("button", { name: "Weekend plan" }));
  const plain = await header("Body of Weekend plan");
  expect(plain.queryByRole("button", { name: labels.fileBrowser })).toBeNull();
  fireEvent.click(plain.getByRole("button", { name: labels.back }));
  expect(await screen.findByText("Body of What is open?")).toBeTruthy();
});
