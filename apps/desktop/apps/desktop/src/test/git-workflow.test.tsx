import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ChangedFiles } from "../components/ChangedFiles";
import type { ChatThread, GitAction, GitResult, GitStatus } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const thread: ChatThread = {
  id: "w", title: "Fix", createdAt: "then", updatedAt: "now",
  messages: [{ id: "r", role: "assistant", markdown: "Done", createdAt: "now" }],
  changes: [{ path: "a.ts", additions: 1, deletions: 0 }, { path: "b.ts", additions: 2, deletions: 1 }],
};
const status: GitStatus = { branch: "fix", head: "abc1234", ahead: 0, behind: 0, upstream: true, remote: true, isDefault: false, files: ["a.ts", "b.ts"], pr: null, prText: true };

it("commits the picked files with an engine-written message, pushes and opens the PR in one step", async () => {
  const url = "https://github.com/o/r/pull/3";
  const runGit = vi.fn(async (): Promise<GitResult> => ({ kind: "committed", sha: "feedbeef1234", pushed: true, branch: "fix", pr: url }));
  const openMarkdownLink = vi.fn(async () => {});
  render(<ChangedFiles thread={thread} folder="/w" data={fixtureData({ threadGit: async () => status, runGit, openMarkdownLink })} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.gitCommit }));
  const files = screen.getByRole("group", { name: labels.gitCommitFiles });
  fireEvent.click(within(files).getByRole("checkbox", { name: "a.ts" }));
  expect(screen.getByText(labels.gitCommitCount.replace("{count}", "1"))).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: labels.gitThenPr }));
  fireEvent.click(screen.getByRole("button", { name: labels.gitSaveCommit }));
  expect(await screen.findByText(labels.gitCommittedPr)).toBeTruthy();
  expect(runGit).toHaveBeenCalledWith("w", { kind: "commit", branch: "fix", message: "", files: ["b.ts"], featureBranch: false, then: "pr" } satisfies GitAction);
  expect(openMarkdownLink).toHaveBeenCalledWith(url);
  expect(screen.getByRole("link", { name: labels.gitOpenPr })).toHaveProperty("href", url);
});

it("searches local and remote branches, switches to a remote one and creates a new branch from the search", async () => {
  const runGit = vi.fn(async (_id: string, action: GitAction): Promise<GitResult> =>
    action.kind === "createBranch" ? { kind: "switched", branch: action.name } : { kind: "switched", branch: "feature" });
  const threadBranches = vi.fn(async () => ({ current: "fix", branches: ["fix", "main"], remotes: ["origin/feature", "origin/release"] }));
  render(<ChangedFiles thread={thread} folder="/w" data={fixtureData({ threadGit: async () => status, runGit, threadBranches })} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.gitSwitchBranch }));
  const search = await screen.findByRole("searchbox", { name: labels.gitBranchSearch });
  expect(await screen.findByRole("button", { name: "origin/release" })).toBeTruthy();
  fireEvent.change(search, { target: { value: "feat" } });
  expect(screen.queryByRole("button", { name: "origin/release" })).toBeNull();
  expect(screen.queryByRole("button", { name: "main" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "origin/feature" }));
  expect(await screen.findByText(labels.gitSwitched)).toBeTruthy();
  expect(runGit).toHaveBeenLastCalledWith("w", { kind: "switchBranch", branch: "fix", name: "origin/feature" });
  fireEvent.click(screen.getByRole("button", { name: labels.gitSwitchBranch }));
  fireEvent.change(await screen.findByRole("searchbox", { name: labels.gitBranchSearch }), { target: { value: "fix/menu" } });
  fireEvent.click(await screen.findByRole("button", { name: labels.gitCreateBranch.replace("{name}", "fix/menu") }));
  expect(await screen.findByText(labels.gitSwitched)).toBeTruthy();
  expect(runGit).toHaveBeenLastCalledWith("w", { kind: "createBranch", branch: "fix", name: "fix/menu" });
});

it("follows the engine's live status between turns and stops while a turn runs", async () => {
  let push: ((s: GitStatus | null) => void) | null = null;
  const stop = vi.fn();
  const watchThreadGit = vi.fn((_id: string, onStatus: (s: GitStatus | null) => void) => { push = onStatus; return stop; });
  const view = (busy: boolean) => <ChangedFiles thread={thread} streaming={busy} folder="/w" data={fixtureData({ threadGit: async () => status, runGit: vi.fn(), watchThreadGit })} />;
  const { rerender } = render(view(false));
  expect(await screen.findByText("abc1234")).toBeTruthy();
  push!({ ...status, head: "beef001", ahead: 3 });
  expect(await screen.findByText("beef001")).toBeTruthy();
  expect(screen.getByText(labels.gitAheadChip.replace("{n}", "3"))).toBeTruthy();
  rerender(view(true));
  expect(stop).toHaveBeenCalled();
});

it("publishes a folder with no remote only after the name is confirmed, private by default", async () => {
  const runGit = vi.fn(async (): Promise<GitResult> => ({ kind: "published", url: "https://github.com/me/w", repository: "me/w" }));
  const openMarkdownLink = vi.fn(async () => {});
  render(<ChangedFiles thread={{ ...thread, worktreePath: "/tmp/my app" }} folder="/w" data={fixtureData({ threadGit: async () => ({ ...status, remote: false, upstream: false }), runGit, openMarkdownLink })} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.gitPublish }));
  const name = screen.getByRole("textbox", { name: labels.gitRepositoryNameLabel });
  expect(name).toHaveProperty("value", "my-app");
  expect(screen.getByRole("radio", { name: labels.gitPrivate }).getAttribute("aria-checked")).toBe("true");
  expect(runGit).not.toHaveBeenCalled();
  fireEvent.change(name, { target: { value: "me/w" } });
  fireEvent.click(screen.getByRole("button", { name: labels.gitPublishSubmit }));
  expect(await screen.findByText(labels.gitPublished)).toBeTruthy();
  expect(runGit).toHaveBeenCalledWith("w", { kind: "publish", branch: "fix", repository: "me/w", public: false });
  expect(openMarkdownLink).toHaveBeenCalledWith("https://github.com/me/w");
});

it("shows the branch's pull request with checks and comments, read-only", async () => {
  const { PullRequestPanel } = await import("../components/PullRequestPanel");
  const url = "https://github.com/o/r/pull/7";
  const openMarkdownLink = vi.fn(async () => {});
  const threadPullRequest = vi.fn(async () => ({ number: 7, repository: "o/r", title: "Fix menu", body: "Closes the menu on blur.", url, state: "open" as const,
    isDraft: false, author: "me", mergeability: "conflicting" as const, additions: 3, deletions: 1, changedFiles: 2, headBranch: "fix", baseBranch: "main",
    reviewers: ["you"], commentCount: 1,
    checks: [{ name: "ci / test", status: "failure" as const, url: "https://github.com/o/r/actions/runs/1", required: true }, { name: "lint", status: "success" as const, url: null, required: false }],
    comments: [{ author: "you", body: "Please add a test.", createdAt: "2026-12-03T00:00:00Z", path: null, reviewState: "CHANGES_REQUESTED", url: null }] }));
  render(<PullRequestPanel data={fixtureData({ threadPullRequest, openMarkdownLink })} threadId="w" onClose={() => {}} />);
  expect(await screen.findByText("#7 Fix menu")).toBeTruthy();
  expect(screen.getByText(labels.prConflicts)).toBeTruthy();
  expect(screen.getByText(labels.prChecksFailing.replace("{n}", "1"))).toBeTruthy();
  expect(screen.getByText("Please add a test.")).toBeTruthy();
  expect(screen.getByText("changes requested")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "ci / test" }));
  expect(openMarkdownLink).toHaveBeenCalledWith("https://github.com/o/r/actions/runs/1");
  fireEvent.click(screen.getByRole("button", { name: labels.prOpenGithub }));
  expect(openMarkdownLink).toHaveBeenLastCalledWith(url);
  expect(screen.queryByRole("button", { name: /merge$/i })).toBeNull();
});

it("offers the PR details from the Git card when the branch has an open PR", async () => {
  const onShowPr = vi.fn();
  render(<ChangedFiles thread={thread} folder="/w" onShowPr={onShowPr} data={fixtureData({ threadGit: async () => ({ ...status, pr: "https://github.com/o/r/pull/7" }), runGit: vi.fn(), threadPullRequest: async () => null })} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.gitPrDetails }));
  expect(onShowPr).toHaveBeenCalled();
});
