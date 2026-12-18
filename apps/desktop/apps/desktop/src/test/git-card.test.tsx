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
  prText: true,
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
      return { kind: "pr", url, status: "created" };
    });
    const openMarkdownLink = vi.fn(async () => {});
    const data = fixtureData({ threadGit: async () => status, runGit, openMarkdownLink });
    render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Commit" }));
    const input = screen.getByLabelText("Commit message");
    expect(input).toHaveProperty("value", "");
    expect(input.getAttribute("placeholder")).toBe("Leave empty and Arca writes it from the changes");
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
    await waitFor(() => expect(screen.getByRole("button", { name: "Create PR" })).toHaveProperty("disabled", false), {
      timeout: 5000,
    });
    expect(screen.queryByRole("img")).toBeNull();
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
    expect(await screen.findByText("↑2")).toBeTruthy();
    expect(screen.getByText("↓1")).toBeTruthy();
    expect(screen.getByLabelText("Ahead of the remote by 2")).toBeTruthy();
    expect(screen.getByLabelText("Behind the remote by 1")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Pull" }).className).toContain("primary");
    expect(screen.getByRole("button", { name: "Push" }).className).not.toContain("primary");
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

it.each(["starting", "running"])("blocks submission while the thread is %s", async (status) => {
  const runGit = vi.fn();
  const data = fixtureData({ threadGit: async () => initial, runGit });
  const view = (t: ChatThread) => <ChangedFiles thread={t} folder="/work" data={data} />;
  const { rerender } = render(view(thread));
  fireEvent.click(await screen.findByRole("button", { name: "Commit" }));
  rerender(view({ ...thread, status }));
  const submit = screen.getByRole("button", { name: "Commit changes" });
  expect(submit).toHaveProperty("disabled", true);
  fireEvent.submit(submit.closest("form")!);
  expect(runGit).not.toHaveBeenCalled();
});

it("requires an engine with PR text support to create a PR", async () => {
  const data = fixtureData({ threadGit: async () => ({ ...initial, upstream: true, prText: false }), runGit: vi.fn() });
  render(<ChangedFiles thread={thread} folder="/work" data={data} />);
  await screen.findByText("fix-save");
  expect(screen.getByRole("button", { name: "Create PR" })).toHaveProperty("disabled", true);
  expect(screen.queryByLabelText("PR title")).toBeNull();
  expect(screen.getByText(/Update Arca/)).toBeTruthy();
});

it("keeps edits across streaming deltas and refreshes once the turn finishes", async () => {
  const threadGit = vi.fn(async () => initial);
  const data = fixtureData({ threadGit, runGit: vi.fn() });
  const view = (t: ChatThread, streaming = false) => <ChangedFiles thread={t} streaming={streaming} folder="/work" data={data} />;
  const { rerender } = render(view(thread));
  fireEvent.click(await screen.findByRole("button", { name: "Commit" }));
  fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "Keep my edits" } });
  rerender(view(thread, true));
  rerender(view({ ...thread, updatedAt: "delta", changes: [], messages: [{ ...reply, id: "r2" }] }, true));
  expect(threadGit).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("button", { name: "Commit changes" })).toHaveProperty("disabled", true);
  rerender(view({ ...thread, updatedAt: "done", messages: [{ ...reply, id: "r2" }] }));
  await waitFor(() => expect(screen.getByRole("button", { name: "Commit changes" })).toHaveProperty("disabled", false));
  expect(threadGit).toHaveBeenCalledTimes(2);
  expect(screen.getByLabelText("Commit message")).toHaveProperty("value", "Keep my edits");
  rerender(view({ ...thread, id: "other-thread" }));
  await screen.findByText(initial.head!);
  expect(screen.queryByLabelText("Commit message")).toBeNull();
});

it("explains when the engine opened an existing PR", async () => {
  const url = "https://github.com/example/app/pull/9";
  const openMarkdownLink = vi.fn(async () => {});
  const data = fixtureData({
    threadGit: async () => ({ ...initial, upstream: true }),
    runGit: async () => ({ kind: "pr", status: "opened_existing", url }),
    openMarkdownLink,
  });
  render(<ChangedFiles thread={thread} folder="/work" data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: "Create PR" }));
  fireEvent.click(screen.getByRole("button", { name: "Open pull request" }));
  expect(await screen.findByText(/Your title and description were not applied/)).toBeTruthy();
  expect(openMarkdownLink).toHaveBeenCalledExactlyOnceWith(url);
});

describe("pull and switch branch", () => {
  const branches = { current: "fix-save", branches: ["fix-save", "main", "dev"] };
  const upstream = { ...initial, upstream: true, behind: 2 };

  it("lists local branches, switches to the picked one and re-reads the status", async () => {
    let status = upstream;
    const runGit = vi.fn(async (_id: string, action: GitAction): Promise<GitResult> => {
      if (action.kind === "switchBranch") status = { ...status, branch: action.name, isDefault: true };
      return { kind: "switched", branch: "main" };
    });
    const threadBranches = vi.fn(async () => branches);
    const data = fixtureData({ threadGit: async () => status, runGit, threadBranches });
    render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Switch branch" }));
    expect(threadBranches).toHaveBeenCalledWith("worktree");
    expect(await screen.findByRole("button", { name: "dev" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "fix-save" })).toHaveProperty("disabled", true);
    fireEvent.click(screen.getByRole("button", { name: "main" }));
    expect(await screen.findByText("Switched branch.")).toBeTruthy();
    expect(runGit).toHaveBeenCalledExactlyOnceWith("worktree", { kind: "switchBranch", branch: "fix-save", name: "main" });
    await waitFor(() => expect(screen.getByRole("button", { name: "Switch branch" }).textContent).toBe("main"));
  });

  it("shows the engine's own text when switching or pulling is refused", async () => {
    const dirty = "Your local changes would be overwritten by checkout of main.";
    const conflict = "CONFLICT (content): Merge conflict in app.ts";
    const runGit = vi.fn(async (_id: string, action: GitAction): Promise<GitResult> => ({
      error: "failed",
      message: action.kind === "pull" ? conflict : dirty,
    }));
    const data = fixtureData({ threadGit: async () => upstream, runGit, threadBranches: async () => branches });
    render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Switch branch" }));
    fireEvent.click(await screen.findByRole("button", { name: "main" }));
    expect((await screen.findByRole("alert")).textContent).toContain(dirty);
    expect(screen.getByRole("button", { name: "Switch branch" }).textContent).toBe("fix-save");
    await waitFor(() => expect(screen.getByRole("button", { name: "Pull" })).toHaveProperty("disabled", false));
    fireEvent.click(screen.getByRole("button", { name: "Pull" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain(conflict));
    expect(runGit).toHaveBeenLastCalledWith("worktree", { kind: "pull", branch: "fix-save" });
  });

  it("pulls and reports the result; Pull needs an upstream", async () => {
    const runGit = vi.fn(async (): Promise<GitResult> => ({ kind: "pulled", upToDate: false }));
    const data = fixtureData({ threadGit: async () => upstream, runGit, threadBranches: async () => branches });
    const view = render(<ChangedFiles thread={thread} folder="/work" data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "Pull" }));
    expect(await screen.findByText("Pulled the latest changes.")).toBeTruthy();
    view.unmount();
    render(<ChangedFiles thread={thread} folder="/work" data={fixtureData({ threadGit: async () => initial, runGit, threadBranches: async () => branches })} />);
    await screen.findByText("fix-save");
    expect(screen.getByRole("button", { name: "Pull" })).toHaveProperty("disabled", true);
  });

  it("shows chips only for non-zero counts and promotes Push when only ahead", async () => {
    const tracked = { ...initial, upstream: true };
    const view = render(
      <ChangedFiles thread={thread} folder="/work" data={fixtureData({ threadGit: async () => tracked, runGit: vi.fn() })} />,
    );
    await screen.findByText("fix-save");
    expect(screen.queryByText(/[↑↓]/)).toBeNull();
    expect(screen.queryByText(/ahead|behind/)).toBeNull();
    for (const name of ["Push", "Pull"]) expect(screen.getByRole("button", { name }).className).not.toContain("primary");
    view.unmount();
    render(
      <ChangedFiles
        thread={thread}
        folder="/work"
        data={fixtureData({ threadGit: async () => ({ ...tracked, ahead: 3 }), runGit: vi.fn() })}
      />,
    );
    expect(await screen.findByText("↑3")).toBeTruthy();
    expect(screen.queryByText(/↓/)).toBeNull();
    expect(screen.getByRole("button", { name: "Push" }).className).toContain("primary");
    expect(screen.getByRole("button", { name: "Pull" }).className).not.toContain("primary");
  });
});
