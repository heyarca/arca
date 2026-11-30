import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ChangedFiles } from "../components/ChangedFiles";
import type { ChatThread, GitAction, GitResult, GitStatus } from "../data/contract";
import { fixtureData } from "./fixtures";

const reply = {
  id: "r1",
  role: "assistant" as const,
  markdown: "Fix the save button\nKeep the dialog open on error.",
  createdAt: "now",
};
const thread: ChatThread = {
  id: "worktree",
  title: "Fix save",
  createdAt: "then",
  updatedAt: "now",
  messages: [reply],
  changes: [{ path: "app.ts", additions: 2, deletions: 1 }],
};
const initial: GitStatus = {
  branch: "fix-save",
  head: "abc1234",
  ahead: 0,
  behind: 0,
  upstream: false,
  remote: true,
  isDefault: false,
  files: ["app.ts", "unrelated.md"],
  pr: null,
};

describe("git actions in a chat", () => {
  it("commits only listed files, pushes, and opens the PR with edited text", async () => {
    let status = initial;
    const url = "https://github.com/example/app/pull/4";
    const runGit = vi.fn(async (_id: string, action: GitAction): Promise<GitResult> => {
      if (action.kind === "commit") {
        status = { ...status, files: ["unrelated.md"], head: "1234abc" };
        return { kind: "committed", sha: "1234abc12345" };
      }
      if (action.kind === "push") {
        status = { ...status, upstream: true };
        return { kind: "pushed" };
      }
      status = { ...status, pr: url };
      return { kind: "pr", url };
    });
    const openMarkdownLink = vi.fn(async () => {});
    const data = fixtureData({ threadGit: async () => status, runGit, openMarkdownLink });
    render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Commit" }));
    const input = screen.getByLabelText("Commit message");
    expect(input).toHaveProperty("value", "Fix the save button");
    fireEvent.change(input, { target: { value: "Keep edits on error" } });
    fireEvent.click(screen.getByRole("button", { name: "Commit changes" }));
    expect(await screen.findByText("1234abc1")).toBeTruthy();
    expect(runGit).toHaveBeenCalledWith("worktree", {
      kind: "commit",
      branch: "fix-save",
      message: "Keep edits on error",
      files: ["app.ts"],
      featureBranch: false,
    });
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    await screen.findByText("0 ahead · 0 behind", {}, { timeout: 5000 });
    fireEvent.click(screen.getByRole("button", { name: "Create PR" }));
    expect(screen.getByLabelText("PR title")).toHaveProperty("value", "Fix the save button");
    expect(screen.getByLabelText("Description")).toHaveProperty("value", reply.markdown);
    fireEvent.change(screen.getByLabelText("Description"), {
      target: { value: "Tested with a failed save." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open pull request" }));
    expect(await screen.findByRole("link", { name: "Open pull request" })).toHaveProperty("href", url);
    expect(openMarkdownLink).toHaveBeenCalledExactlyOnceWith(url);
    expect(runGit).toHaveBeenLastCalledWith("worktree", {
      kind: "createPr",
      branch: "fix-save",
      title: "Fix the save button",
      body: "Tested with a failed save.",
    });
  });

  it("reads the branch again after an agent reply, even without a checkpoint", async () => {
    let status = initial;
    const data = fixtureData({ threadGit: async () => status, runGit: vi.fn() });
    const { rerender } = render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    await screen.findByText("fix-save");
    status = {
      ...initial,
      head: "f001123",
      upstream: true,
      ahead: 2,
      behind: 1,
      files: [],
      pr: "https://github.com/example/app/pull/8",
    };
    rerender(
      <ChangedFiles
        thread={{ ...thread, changes: [], messages: [...thread.messages, { ...reply, id: "after-push" }] }}
        folder="/work"
        data={data}
      />,
    );
    expect(await screen.findByText("2 ahead · 1 behind")).toBeTruthy();
    expect(screen.getByText("f001123")).toBeTruthy();
    expect(screen.getByRole("link")).toHaveProperty("href", status.pr);
  });

  it("hides Git in ordinary folders and explains a missing remote", async () => {
    const threadGit = vi
      .fn<() => Promise<GitStatus | null>>()
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce({ ...initial, remote: false });
    const data = fixtureData({ threadGit, runGit: vi.fn() });
    const { rerender } = render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    await waitFor(() => expect(threadGit).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("button", { name: "Commit" })).toBeNull();
    rerender(<ChangedFiles thread={{ ...thread, updatedAt: "later" }} folder="/work" data={data} />);
    expect(await screen.findByText(/No remote\. Ask Arca/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Push" })).toHaveProperty("disabled", true);
  });

  it("keeps rejected actions readable and opens a feature branch from the default by choice", async () => {
    const data = fixtureData({
      threadGit: async () => ({ ...initial, isDefault: true, branch: "main" }),
      runGit: vi.fn(async () => ({ error: "rejected" as const })),
    });
    render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Commit" }));
    expect(screen.getByRole("checkbox")).toHaveProperty("checked", true);
    fireEvent.click(screen.getByRole("button", { name: "Commit changes" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Ask Arca to reconcile");
  });
});
