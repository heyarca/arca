import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
  fireEvent.click(list.getByRole("button", { name: labels.history }));
  fireEvent.click(list.getByRole("button", { name: labels.archivedChats }));
  expect(await list.findByRole("button", { name: "Earlier release" })).toBeTruthy();
});

it("renames and removes a project from its menu, and the list follows the engine", async () => {
  const labels = catalogs.en;
  let projects = [{ id: "p", title: "Synthetic Orchard", workspaceRoot: "/synthetic/orchard" }];
  const edits: unknown[] = [];
  render(<App data={fixtureData({
    listProjects: async () => projects,
    listChatThreads: async () => [],
    editProject: async (id, change) => {
      edits.push({ id, ...change });
      projects = change.remove ? [] : projects.map((p) => ({ ...p, title: change.title ?? p.title }));
    },
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  await list.findByText("Synthetic Orchard");
  const menuLabel = labels.projectActions.replace("{project}", "Synthetic Orchard");
  fireEvent.click(list.getByRole("button", { name: menuLabel }));
  fireEvent.click(screen.getByRole("menuitem", { name: labels.projectRename }));
  const field = list.getByRole("textbox", { name: labels.threadRenameLabel });
  fireEvent.change(field, { target: { value: "Arca Notes" } });
  fireEvent.keyDown(field, { key: "Enter" });
  expect(await list.findByText("Arca Notes")).toBeTruthy();
  fireEvent.click(list.getByRole("button", { name: labels.projectActions.replace("{project}", "Arca Notes") }));
  fireEvent.click(screen.getByRole("menuitem", { name: labels.projectRemove }));
  fireEvent.click(within(list.getByRole("alertdialog")).getByRole("button", { name: labels.projectRemove }));
  await screen.findByText(labels.emptyChats);
  expect(edits).toEqual([{ id: "p", title: "Arca Notes" }, { id: "p", remove: true }]);
});

it("starts a new chat in a project with that project's default place and model", async () => {
  const labels = catalogs.en;
  localStorage.removeItem("arcaThreadModel:new");
  render(<App data={fixtureData({
    listProjects: async () => [{ id: "p", title: "Synthetic Orchard", workspaceRoot: "/synthetic/orchard", canWorktree: true,
      defaultThreadEnvMode: "worktree", defaultModelSelection: { instanceId: "codex", model: "gpt-test" } }],
    listChatThreads: async () => [],
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  await list.findByText("Synthetic Orchard");
  fireEvent.click(list.getByRole("button", { name: labels.newChatInProject.replace("{project}", "Synthetic Orchard") }));
  expect(JSON.parse(localStorage.getItem("arcaThreadModel:new") ?? "null")).toEqual({ provider: "codex", model: "gpt-test" });
  expect(await screen.findByRole("radio", { name: labels.runInWorktree, checked: true })).toBeTruthy();
});

it("starts the main chat from the sidebar: its first message makes the thread that stays on top", async () => {
  const labels = catalogs.en;
  const at = "2026-12-04T09:00:00Z";
  const id = "a".repeat(64);
  let threads: ChatThread[] = [];
  render(<App data={fixtureData({
    listChatThreads: async () => threads,
    createChatThread: async () => {
      threads = [{ id, title: "Plan my day", createdAt: at, updatedAt: at, messages: [{ id: "u", role: "user", markdown: "Plan my day", createdAt: at }] }];
      return { ...threads[0]!, messages: [] };
    },
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  fireEvent.click(await list.findByRole("button", { name: labels.mainChat }));
  const composer = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.change(composer, { target: { value: "Plan my day" } });
  fireEvent.keyDown(composer, { key: "Enter" });
  await waitFor(() => expect(JSON.parse(localStorage.getItem("arcaSidebarPrefs") ?? "{}").mainThread).toBe(id));
  const top = within(await list.findByRole("region", { name: labels.systemChats }));
  expect(await top.findByRole("button", { name: "Plan my day" })).toBeTruthy();
  expect(list.queryByRole("button", { name: labels.mainChat })).toBeNull();
});
