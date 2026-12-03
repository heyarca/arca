import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatSelection, ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const project = { id: "proj", title: "demo-repo", workspaceRoot: "/Users/me/demo-repo", canWorktree: true };
const branches = ["main", "release", "feature-a", "feature-b", "feature-c", "feature-d", "feature-e", "feature-f", "hotfix"];

function setup(extra: Partial<DesktopData> = {}) {
  const created: ChatSelection[] = [];
  const data = { ...fixtureData({
    listChatThreads: async () => [],
    createChatThread: async (selection) => { created.push(selection!); return { id: "p1", title: "x", createdAt: at, updatedAt: at, messages: [] }; },
    ...extra,
  }),
    listProjects: async () => [project],
    projectBranches: async () => ({ current: "main", branches }),
  } as DesktopData;
  return { created, data };
}

async function chooseWorktree() {
  const radio = await screen.findByRole("radio", { name: labels.runInWorktree });
  await waitFor(() => expect((radio as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(radio);
}

const send = (text: string) => {
  fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: text } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
};

describe("new worktree base branch", () => {
  it("starts from the current branch unless another local branch is picked, and filters long lists", async () => {
    const { created, data } = setup();
    render(<App data={data} />);
    // Open the project's new chat from the sidebar group.
    fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", "demo-repo") }));
    await chooseWorktree();
    const chip = await screen.findByRole("button", { name: labels.baseBranchPick });
    expect(chip.textContent).toBe("main");
    fireEvent.click(chip);
    // More than 8 branches: a filter box appears.
    fireEvent.change(screen.getByRole("searchbox", { name: labels.baseBranchFilter }), { target: { value: "REL" } });
    const list = within(screen.getByRole("list", { name: labels.gitBranchList }));
    expect(list.getAllByRole("button").map((b) => b.textContent)).toEqual(["release"]);
    fireEvent.click(list.getByRole("button", { name: "release" }));
    expect(screen.getByRole("button", { name: labels.baseBranchPick }).textContent).toBe("release");
    send("run the tests");
    await waitFor(() => expect(created).toMatchObject([{ projectId: "proj", workspace: "worktree", baseRef: "release" }]));
  });

  it("sends no baseRef for the default branch and drops a pick when switching back to the folder", async () => {
    const { created, data } = setup();
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", "demo-repo") }));
    await chooseWorktree();
    fireEvent.click(await screen.findByRole("button", { name: labels.baseBranchPick }));
    fireEvent.click(within(screen.getByRole("list", { name: labels.gitBranchList })).getByRole("button", { name: "hotfix" }));
    fireEvent.click(screen.getByRole("radio", { name: labels.runInFolder }));
    expect(screen.queryByRole("button", { name: labels.baseBranchPick })).toBeNull();
    fireEvent.click(screen.getByRole("radio", { name: labels.runInWorktree }));
    expect((await screen.findByRole("button", { name: labels.baseBranchPick })).textContent).toBe("main");
    send("go");
    await waitFor(() => expect(created).toHaveLength(1));
    expect(created[0]).toMatchObject({ workspace: "worktree" });
    expect(created[0]).not.toHaveProperty("baseRef");
  });

  it("has Korean copy for the picker", async () => {
    localStorage.setItem("appLanguage", "ko");
    const { data } = setup();
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: catalogs.ko.newChatInProject.replace("{project}", "demo-repo") }));
    const radio = await screen.findByRole("radio", { name: catalogs.ko.runInWorktree });
    await waitFor(() => expect((radio as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(radio);
    expect(await screen.findByText(catalogs.ko.baseBranch)).toBeTruthy();
    expect(screen.getByRole("button", { name: catalogs.ko.baseBranchPick })).toBeTruthy();
    localStorage.removeItem("appLanguage");
  });
});

describe("deleting a chat that owns a worktree", () => {
  const owned: ChatThread = { id: "a", title: "Fix login", createdAt: at, updatedAt: at, worktreePath: "/wt/fix-login", messages: [{ id: "m", role: "assistant", markdown: "ok", createdAt: at }] };

  async function remove(result: { keptWorktree?: string } | null) {
    let rows = [owned];
    const deleteChatThread = vi.fn(async () => { rows = []; return result; });
    render(<App data={fixtureData({ listChatThreads: async () => rows, deleteChatThread, manageChatThread: async () => {}, listArchivedChatThreads: async () => [] })} />);
    const list = within(await screen.findByRole("region", { name: labels.recentChats }));
    fireEvent.contextMenu(await list.findByRole("button", { name: "Fix login" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadDelete }));
    fireEvent.click(within(list.getByRole("alertdialog")).getByRole("button", { name: labels.threadDelete }));
    await waitFor(() => expect(deleteChatThread).toHaveBeenCalledWith("a"));
    return list;
  }

  it("tells the user where a worktree with unsaved changes stays", async () => {
    const list = await remove({ keptWorktree: "/wt/fix-login" });
    expect((await list.findByRole("status")).textContent).toContain(labels.worktreeKept.replace("{path}", "/wt/fix-login"));
    fireEvent.click(list.getByRole("button", { name: labels.closeSheet }));
    expect(list.queryByText(/\/wt\/fix-login/)).toBeNull();
  });

  it("says nothing when the worktree was removed", async () => {
    const list = await remove(null);
    await waitFor(() => expect(list.queryByRole("button", { name: "Fix login" })).toBeNull());
    expect(list.queryByText(/\/wt\//)).toBeNull();
  });
});

describe("existing worktrees", () => {
  it("continues in an unused worktree and cleans up only on request", async () => {
    let worktrees = [{ branch: "fix-menu", path: "/wt/fix-menu", inUse: false }, { branch: "busy", path: "/wt/busy", inUse: true }];
    const cleanupWorktrees = vi.fn(async () => { worktrees = []; return { removed: ["/wt/fix-menu"], kept: ["/wt/dirty"] }; });
    const { created, data } = setup();
    const withTrees = { ...data, projectBranches: async () => ({ current: "main", branches: ["main"], worktrees }), cleanupWorktrees } as DesktopData;
    render(<App data={withTrees} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", "demo-repo") }));
    await chooseWorktree();
    fireEvent.click(await screen.findByRole("button", { name: labels.baseBranchPick }));
    const existing = within(screen.getByRole("list", { name: labels.worktreeExisting }));
    expect(existing.getAllByRole("button").map((b) => b.textContent)).toEqual(["fix-menu"]);
    fireEvent.click(existing.getByRole("button", { name: "fix-menu" }));
    expect(screen.getByRole("button", { name: labels.baseBranchPick }).textContent).toBe(labels.worktreeReuseShown.replace("{branch}", "fix-menu"));
    expect(cleanupWorktrees).not.toHaveBeenCalled();
    send("continue the fix");
    await waitFor(() => expect(created).toMatchObject([{ projectId: "proj", workspace: "worktree", worktreePath: "/wt/fix-menu" }]));
    expect(created[0]!.baseRef).toBeUndefined();
  });

  it("names how many worktrees were removed and kept", async () => {
    const cleanupWorktrees = vi.fn(async () => ({ removed: ["/wt/a"], kept: ["/wt/dirty"] }));
    const { data } = setup();
    render(<App data={{ ...data, projectBranches: async () => ({ current: "main", branches: ["main"], worktrees: [{ branch: "a", path: "/wt/a", inUse: false }] }), cleanupWorktrees } as DesktopData} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", "demo-repo") }));
    await chooseWorktree();
    fireEvent.click(await screen.findByRole("button", { name: labels.baseBranchPick }));
    fireEvent.click(screen.getByRole("button", { name: labels.worktreeCleanup }));
    // A second press inside the confirmation, which names what goes, does the deleting.
    expect(cleanupWorktrees).not.toHaveBeenCalled();
    const confirm = within(screen.getByRole("alertdialog", { name: labels.worktreeCleanup }));
    expect(confirm.getByText("/wt/a")).toBeTruthy();
    fireEvent.click(confirm.getByRole("button", { name: labels.worktreeCleanup }));
    expect(await screen.findByText(labels.worktreeCleaned.replace("{removed}", "1").replace("{kept}", "1"))).toBeTruthy();
    expect(cleanupWorktrees).toHaveBeenCalledWith("proj");
  });
});
