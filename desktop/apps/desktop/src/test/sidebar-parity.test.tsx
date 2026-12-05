import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatThread, DesktopData, ThreadAction } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const hex = (n: number) => String(n).padStart(64, "0");
const at = "2026-12-03T09:00:00Z";
const later = new Date(Date.now() + 86_400_000).toISOString();
const row = (n: number, title: string, extra: Partial<ChatThread> = {}): ChatThread =>
  ({ id: hex(n), title, projectId: "p", createdAt: at, updatedAt: at, messages: [{ id: `m${n}`, role: "assistant", markdown: `Body ${title}`, createdAt: at }], ...extra });
const done = { id: "r1", status: "completed", completedAt: "2026-12-03T10:00:00Z" };
const projects = [{ id: "p", title: "Orchard", workspaceRoot: "/orchard", canWorktree: true }];

type Calls = [string, ThreadAction][];
function setup(list: ChatThread[], extra: Partial<DesktopData> = {}) {
  const calls: Calls = [];
  let current = list;
  const data = fixtureData({
    listProjects: async () => projects,
    listChatThreads: async () => current,
    manageChatThread: async (id, action) => { calls.push([id, action]); },
    ...extra,
  });
  render(<App data={data} />);
  return { calls, set: (next: ChatThread[]) => { current = next; } };
}
const sidebar = async () => within(await screen.findByRole("region", { name: labels.recentChats }));

afterEach(() => vi.useRealTimers());

describe("sidebar status and read state", () => {
  it("shows what each chat is waiting on and marks a chat as seen when it opens", async () => {
    const { calls } = setup([
      row(1, "Needs a yes", { pendingRuntimeRequest: { kind: "command_approval" }, status: "waiting" }),
      row(2, "Broken run", { latestRun: { id: "r", status: "failed", completedAt: "2026-12-03T10:00:00Z" }, lastVisitedAt: "2026-12-03T09:00:00Z" }),
      row(3, "Fresh result", { latestRun: done, lastVisitedAt: "2026-12-03T09:30:00Z" }),
      row(4, "Old news", { latestRun: done, lastVisitedAt: "2026-12-03T11:00:00Z" }),
    ]);
    const list = await sidebar();
    const pill = (name: string) => list.getByRole("button", { name }).querySelector(".thread-status")?.textContent ?? null;
    expect(await list.findByRole("button", { name: "Needs a yes" })).toBeTruthy();
    expect(pill("Needs a yes")).toBe(labels.threadStatusApproval);
    expect(pill("Broken run")).toBe(labels.threadStatusFailed);
    expect(pill("Fresh result")).toBe(labels.threadStatusCompleted);
    expect(pill("Old news")).toBeNull();
    fireEvent.click(list.getByRole("button", { name: "Fresh result" }));
    await waitFor(() => expect(calls).toContainEqual([hex(3), { action: "visit", opened: true }]));
  });

  it("follows the engine without a reload: a finished run shows up on the next poll", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const { set } = setup([row(1, "Background job", { status: "running" })]);
    const list = await sidebar();
    await waitFor(() => expect(within(list.getByRole("button", { name: "Background job" })).getByText(labels.threadStatusWorking)).toBeTruthy());
    set([row(1, "Background job", { latestRun: done, lastVisitedAt: "2026-12-03T09:00:00Z" })]);
    await act(async () => { vi.advanceTimersByTime(4100); });
    await waitFor(() => expect(within(list.getByRole("button", { name: "Background job" })).getByText(labels.threadStatusCompleted)).toBeTruthy());
  });

  it("keeps child threads out of the list and out of the ⌘1–9 order", async () => {
    setup([
      row(1, "Parent chat"),
      row(2, "Helper", { lineage: { parentThreadId: hex(1), relationshipToParent: "subagent", rootThreadId: hex(1) } }),
      row(3, "Side question", { lineage: { parentThreadId: hex(1), relationshipToParent: null, rootThreadId: hex(1), sideChat: true } }),
      row(4, "Second chat", { updatedAt: "2026-12-02T09:00:00Z" }),
    ]);
    const list = await sidebar();
    await list.findByRole("button", { name: "Parent chat" });
    expect(list.queryByRole("button", { name: "Helper" })).toBeNull();
    expect(list.queryByRole("button", { name: "Side question" })).toBeNull();
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(await screen.findByText("Body Second chat")).toBeTruthy();
  });
});

describe("settle, snooze and undo", () => {
  it("settles from the menu, offers Undo for five seconds and puts it back", async () => {
    const { calls } = setup([row(1, "Finished job", { latestRun: done, lastVisitedAt: "2026-12-03T11:00:00Z" })]);
    const list = await sidebar();
    fireEvent.contextMenu(await list.findByRole("button", { name: "Finished job" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadSettle }));
    await waitFor(() => expect(calls).toContainEqual([hex(1), { action: "settle", expectedRunId: "r1" }]));
    const toast = (await list.findByText(labels.undoSettle)).closest('[role="status"]');
    expect(toast).not.toBeNull();
    fireEvent.click(within(toast as HTMLElement).getByRole("button", { name: new RegExp(labels.undo) }));
    await waitFor(() => expect(calls).toContainEqual([hex(1), { action: "unsettle", restoreUnsettledAt: null }]));
  });

  it("shelves settled and snoozed chats and returns them when the engine says so", async () => {
    setup([
      row(1, "Active chat"),
      row(2, "Put away", { settledOverride: "settled", settledAt: at }),
      row(3, "Later", { snoozedUntil: later, snoozedAt: at }),
    ]);
    const list = await sidebar();
    await list.findByRole("button", { name: "Active chat" });
    expect(list.queryByRole("button", { name: "Put away" })).toBeNull();
    expect(list.queryByRole("button", { name: "Later" })).toBeNull();
    fireEvent.click(list.getByRole("button", { name: labels.history }));
    expect(within(list.getByRole("region", { name: labels.sectionSnoozed })).getByRole("button", { name: "Later" })).toBeTruthy();
    fireEvent.click(within(list.getByRole("region", { name: labels.sectionSettled })).getByRole("button", { name: new RegExp(labels.sectionSettled) }));
    expect(await list.findByRole("button", { name: "Put away" })).toBeTruthy();
  });

  it("snoozes with a preset and wakes a snoozed chat from its menu", async () => {
    const { calls } = setup([row(1, "Wait a bit", { status: "running" }), row(2, "Sleeping", { snoozedUntil: later, snoozedAt: at })]);
    const list = await sidebar();
    fireEvent.contextMenu(await list.findByRole("button", { name: "Wait a bit" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadSnooze }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.snooze3h }));
    await waitFor(() => expect(calls.find(([, a]) => a.action === "snooze")).toBeTruthy());
    const snooze = calls.find(([, a]) => a.action === "snooze")![1] as { until: string };
    expect(Date.parse(snooze.until) - Date.now()).toBeGreaterThan(2.9 * 3_600_000);
    fireEvent.click(list.getByRole("button", { name: labels.history }));
    fireEvent.contextMenu(within(list.getByRole("region", { name: labels.sectionSnoozed })).getByRole("button", { name: "Sleeping" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadWake }));
    await waitFor(() => expect(calls).toContainEqual([hex(2), { action: "unsnooze" }]));
  });

  it("marks a seen chat unread and regenerates a title from the menu", async () => {
    const { calls } = setup([row(1, "Seen job", { latestRun: done, lastVisitedAt: "2026-12-03T11:00:00Z" })]);
    const list = await sidebar();
    fireEvent.contextMenu(await list.findByRole("button", { name: "Seen job" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadMarkUnread }));
    fireEvent.contextMenu(list.getByRole("button", { name: "Seen job" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadRegenerateTitle }));
    await waitFor(() => expect(calls.map(([, a]) => a.action)).toEqual(expect.arrayContaining(["mark_unread", "regenerate_title"])));
  });

  it("exempts one chat from automatic settling", async () => {
    const { calls } = setup([row(1, "Keep me")]);
    const list = await sidebar();
    fireEvent.contextMenu(await list.findByRole("button", { name: "Keep me" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadAutoSettleNever }));
    await waitFor(() => expect(calls).toContainEqual([hex(1), { action: "auto_settle", enabled: false }]));
  });
});

describe("projects", () => {
  it("filters with a project chip, and ⌘1 jumps to the first card of that project", async () => {
    setup([row(1, "In orchard", { updatedAt: "2026-12-02T09:00:00Z" }), row(2, "Elsewhere", { projectId: "q" })], {
      listProjects: async () => [...projects, { id: "q", title: "Harbor", workspaceRoot: "/harbor" }],
    });
    const list = await sidebar();
    await list.findByRole("button", { name: "Elsewhere" });
    const chips = within(list.getByRole("toolbar", { name: labels.projectChips }));
    // Most recently worked-in project first.
    expect(chips.getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual([labels.projectFilterAll, "Harbor", "Orchard"]);
    fireEvent.click(chips.getByRole("button", { name: "Orchard" }));
    expect(chips.getByRole("button", { name: "Orchard" }).getAttribute("aria-pressed")).toBe("true");
    expect(list.queryByRole("button", { name: "Elsewhere" })).toBeNull();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(await screen.findByText("Body In orchard")).toBeTruthy();
    fireEvent.click(chips.getByRole("button", { name: labels.projectFilterAll }));
    expect(await list.findByRole("button", { name: "Elsewhere" })).toBeTruthy();
  });

  it("pins a project and changes its icon from the project menu", async () => {
    const edits: unknown[] = [];
    setup([], { editProject: async (id, change) => { edits.push({ id, ...change }); } });
    const list = await sidebar();
    // A chip's own menu (right-click), the same as the project row's.
    fireEvent.contextMenu(await list.findByRole("button", { name: "Orchard" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.projectPin }));
    fireEvent.contextMenu(list.getByRole("button", { name: "Orchard" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.projectIconChange }));
    fireEvent.change(list.getByRole("textbox", { name: labels.projectIconField }), { target: { value: "🚀" } });
    fireEvent.click(list.getByRole("button", { name: labels.projectIconApply }));
    await waitFor(() => expect(edits).toEqual([{ id: "p", pinned: true }, { id: "p", projectIcon: { kind: "emoji", emoji: "🚀" } }]));
  });

  it("filters the list to one project and brings projects taken off the list back", async () => {
    let removed = [{ id: "gone", title: "Old repo", workspaceRoot: "/old" }];
    const edits: unknown[] = [];
    setup([row(1, "In orchard"), row(2, "Elsewhere", { projectId: "q" })], {
      listProjects: async () => [...projects, { id: "q", title: "Harbor", workspaceRoot: "/harbor" }],
      listArchivedProjects: async () => removed,
      editProject: async (id, change) => { edits.push({ id, ...change }); if (change.restore) removed = []; },
    });
    const list = await sidebar();
    await list.findByRole("button", { name: "Elsewhere" });
    fireEvent.contextMenu(list.getByRole("button", { name: "Orchard" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.projectFilterOnly }));
    expect(list.queryByRole("button", { name: "Elsewhere" })).toBeNull();
    fireEvent.click(list.getByRole("button", { name: labels.projectFilterClear }));
    expect(await list.findByRole("button", { name: "Elsewhere" })).toBeTruthy();
    fireEvent.click(list.getByRole("button", { name: labels.history }));
    fireEvent.click(list.getByRole("button", { name: labels.projectsRemoved }));
    fireEvent.click(await list.findByRole("button", { name: labels.projectRestore }));
    await waitFor(() => expect(edits).toContainEqual({ id: "gone", restore: true }));
  });

  it("clones a repository from the add menu", async () => {
    const urls: string[] = [];
    setup([], { cloneProject: async (url) => { urls.push(url); return { id: "new", title: "repo", workspaceRoot: "/repo" }; } });
    const list = await sidebar();
    fireEvent.click(await list.findByRole("button", { name: labels.addProjectMore }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.projectClone }));
    fireEvent.change(list.getByRole("textbox", { name: labels.projectCloneUrl }), { target: { value: "https://github.com/a/repo.git" } });
    fireEvent.click(list.getByRole("button", { name: labels.projectCloneGo }));
    await waitFor(() => expect(urls).toEqual(["https://github.com/a/repo.git"]));
  });
});

describe("shortcuts and the palette", () => {
  it("hides and shows the sidebar with ⌘B and steps back and forward with ⌘[ and ⌘]", async () => {
    setup([row(1, "First chat"), row(2, "Second chat", { updatedAt: "2026-12-02T09:00:00Z" })]);
    const list = await sidebar();
    fireEvent.click(await list.findByRole("button", { name: "First chat" }));
    await screen.findByText("Body First chat");
    fireEvent.click(list.getByRole("button", { name: "Second chat" }));
    await screen.findByText("Body Second chat");
    fireEvent.keyDown(window, { key: "[", metaKey: true });
    expect(await screen.findByText("Body First chat")).toBeTruthy();
    fireEvent.keyDown(window, { key: "]", metaKey: true });
    expect(await screen.findByText("Body Second chat")).toBeTruthy();
    fireEvent.keyDown(window, { key: "b", metaKey: true });
    expect(document.querySelector(".swift-shell")!.hasAttribute("data-sidebar-hidden")).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: labels.sidebarShow }));
    expect(document.querySelector(".swift-shell")!.hasAttribute("data-sidebar-hidden")).toBe(false);
  });

  it("starts a chat without a project with ⌥⌘N", async () => {
    setup([row(1, "In orchard")]);
    const list = await sidebar();
    fireEvent.click(await list.findByRole("button", { name: "Orchard" }));
    fireEvent.click(list.getByRole("button", { name: labels.newChatInProject.replace("{project}", "Orchard") }));
    await waitFor(() => expect(list.getByRole("button", { name: "Orchard" }).hasAttribute("data-current")).toBe(true));
    fireEvent.keyDown(window, { key: "n", code: "KeyN", metaKey: true, altKey: true });
    await waitFor(() => expect(list.getByRole("button", { name: "Orchard" }).hasAttribute("data-current")).toBe(false));
  });

  it("searches message text from ⌘K, shows project and branch, and filters commands with >", async () => {
    setup([row(1, "Release notes", { branch: "feature/ship" }), row(2, "Weekend plan", { updatedAt: "2026-12-02T09:00:00Z" })], {
      searchChatThreads: async (query) => query === "gelato" ? [{ threadId: hex(2), snippet: "…the gelato place…" }] : [],
    });
    await sidebar();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const field = screen.getByRole("combobox", { name: labels.cpTitle });
    expect(screen.getAllByRole("option").some((o) => /Orchard · feature\/ship/.test(o.textContent ?? ""))).toBe(true);
    fireEvent.change(field, { target: { value: "ship" } });
    expect(screen.getAllByRole("option").map((o) => o.textContent).join("|")).toContain("Release notes");
    fireEvent.change(field, { target: { value: "gelato" } });
    await waitFor(() => expect(screen.getAllByRole("option").map((o) => o.textContent).join("|")).toContain("the gelato place"));
    fireEvent.change(field, { target: { value: ">sidebar" } });
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual([labels.cpToggleSidebar + "⌘B"]);
  });

  it("offers project actions and theme in the palette", async () => {
    const edits: unknown[] = [];
    setup([], { editProject: async (id, change) => { edits.push({ id, ...change }); } });
    await sidebar();
    await waitFor(() => screen.getByRole("button", { name: "Orchard" }));
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(screen.getByRole("combobox", { name: labels.cpTitle }), { target: { value: ">pin" } });
    fireEvent.click(screen.getByRole("option", { name: labels.cpPinProject.replace("{project}", "Orchard") }));
    await waitFor(() => expect(edits).toEqual([{ id: "p", pinned: true }]));
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.change(screen.getByRole("combobox", { name: labels.cpTitle }), { target: { value: ">dark" } });
    fireEvent.click(screen.getByRole("option", { name: labels.cpThemeDark }));
    expect(document.documentElement.dataset.appearance).toBe("dark");
  });

  it("reports how many chats need attention for the Dock badge", async () => {
    const counts: number[] = [];
    setup([
      row(1, "Needs a yes", { pendingRuntimeRequest: { kind: "command_approval" } }),
      row(2, "Failed", { latestRun: { id: "r", status: "failed", completedAt: "2026-12-03T10:00:00Z" } }),
      row(3, "Quiet"),
    ], { chatAlerts: { enabled: async () => true, setEnabled: async () => {}, setAttention: async (n) => { counts.push(n); }, onOpen: () => () => {}, onQuestionsChanged: () => () => {} } });
    await sidebar();
    await waitFor(() => expect(counts.at(-1)).toBe(2));
  });
});

describe("drafts and dropped files", () => {
  it("marks a chat that holds unsent text and attaches files dropped on a row", async () => {
    setup([row(1, "First chat"), row(2, "Second chat", { updatedAt: "2026-12-02T09:00:00Z" })], { attachmentUrl: () => "blob:none" });
    const list = await sidebar();
    fireEvent.click(await list.findByRole("button", { name: "First chat" }));
    const field = await screen.findByRole("textbox");
    fireEvent.input(field, { target: { value: "half a thought" } });
    await waitFor(() => expect(within(list.getByRole("button", { name: "First chat" })).getByText(labels.threadDraft)).toBeTruthy());
    fireEvent.input(field, { target: { value: "" } });
    await waitFor(() => expect(within(list.getByRole("button", { name: "First chat" })).queryByText(labels.threadDraft)).toBeNull());
    const file = new File(["hello"], "notes.txt", { type: "text/plain" });
    const target = list.getByRole("button", { name: "Second chat" }).closest("li")!;
    fireEvent.dragOver(target, { dataTransfer: { types: ["Files"], files: [file] } });
    fireEvent.drop(target, { dataTransfer: { types: ["Files"], files: [file] } });
    expect(await screen.findByText("Body Second chat")).toBeTruthy();
    expect(await screen.findByText("notes.txt")).toBeTruthy();
  });
});
