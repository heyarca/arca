import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

it("finds a project's chats by its displayed title and opens the matching thread", async () => {
  const labels = catalogs.en;
  const at = "2026-11-30T09:00:00Z";
  const thread = (id: string, title: string, projectId: string): ChatThread => ({
    id, title, projectId, createdAt: at, updatedAt: at,
    messages: [{ id: `${id}-reply`, role: "assistant", markdown: `Reply for ${title}`, createdAt: at }],
  });
  render(<App data={fixtureData({
    listProjects: async () => [
      { id: "project-a", title: "Synthetic Orchard", workspaceRoot: "/synthetic/orchard" },
      { id: "project-b", title: "Synthetic Harbor", workspaceRoot: "/synthetic/harbor" },
    ],
    listChatThreads: async () => [thread("a", "Release checklist", "project-a"), thread("b", "Review notes", "project-b")],
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  await list.findByText("Synthetic Orchard");
  await list.findByRole("button", { name: "Release checklist" });
  fireEvent.click(list.getByRole("button", { name: labels.searchChats }));
  fireEvent.change(list.getByRole("searchbox"), { target: { value: "  ORCHARD  " } });
  const match = list.getByRole("button", { name: "Release checklist" });
  expect(list.queryByRole("button", { name: "Review notes" })).toBeNull();
  fireEvent.click(match);
  expect(await screen.findByText("Reply for Release checklist")).toBeTruthy();
  fireEvent.click(list.getByRole("button", { name: labels.closeSearch }));
  expect(list.getByRole("button", { name: "Review notes" })).toBeTruthy();
});

it("groups realistic rows by project and activity while retaining separate Scratch, System and Archive", async () => {
  const labels = catalogs.en;
  const row = (id: string, title: string, day: string, extra: Partial<ChatThread> = {}): ChatThread =>
    ({ id, title, createdAt: "2026-11-27T09:00:00Z", updatedAt: `2026-11-${day}T09:00:00Z`, messages: [], ...extra });
  render(<App data={fixtureData({
    listProjects: async () => [
      { id: "notes", title: "Arca Notes", workspaceRoot: "/fixture/notes" },
      { id: "desktop", title: "Arca Desktop", workspaceRoot: "/fixture/desktop" },
    ],
    listChatThreads: async () => [
      row("old", "Build checklist", "28", { projectId: "desktop" }),
      row("new", "Build checklist", "30", {
        projectId: "desktop",
        messages: [{ id: "new-message", role: "user", markdown: "Checklist for the latest build", createdAt: "2026-11-30T09:00:00Z" }],
      }),
      row("old", "Duplicate stale row", "27", { projectId: "desktop" }),
      row("notes", "Review drafts", "29", { projectId: "notes" }),
      row("scratch", "Personal plan", "30", { projectId: "internal-scratch" }),
      row("empty", "New chat placeholder", "30", { empty: true }),
      row("arca-briefings", "Morning briefing", "30", { briefing: true }),
      row("schedule", "Scheduled summary", "29", { system: true }),
    ],
    listArchivedChatThreads: async () => [row("archived", "Earlier release", "27", { archived: true })],
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  const desktop = within(await list.findByRole("region", { name: "Arca Desktop" }));
  const checklists = desktop.getAllByRole("button", { name: "Build checklist" });
  expect(checklists).toHaveLength(2);
  fireEvent.click(checklists[0]!);
  expect(await screen.findByText("Checklist for the latest build")).toBeTruthy();
  expect(list.queryByText("Duplicate stale row")).toBeNull();
  expect(list.queryByText("New chat placeholder")).toBeNull();
  expect(within(list.getByRole("region", { name: labels.projectScratch })).getByText("Personal plan")).toBeTruthy();
  const system = within(list.getByRole("region", { name: labels.systemChats }));
  expect(system.getByText("Morning briefing")).toBeTruthy();
  expect(system.getByText("Scheduled summary")).toBeTruthy();
  fireEvent.click(list.getByRole("button", { name: labels.archivedChats }));
  expect(await list.findByRole("button", { name: "Earlier release" })).toBeTruthy();
});
