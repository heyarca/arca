import { App } from "../App";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CheckpointPanel } from "../components/CheckpointPanel";
import { UndoTurn } from "../components/UndoTurn";
import { parsePatch } from "../components/checkpointPatch";
import { fixtureData } from "./fixtures";
import { pickOption } from "./select";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const thread = { id: "t", title: "Test", createdAt: "", updatedAt: "", messages: [], checkpointTurns: [
  { runId: "a", ordinal: 1 }, { runId: "b", ordinal: 2 },
] };
const patch = (path: string, rows = "-old\n+const n = 2;") => ({
  diff: "diff --git a/" + path + " b/" + path + "\n--- a/" + path + "\n+++ b/" + path + "\n@@ -9 +12 @@\n" + rows,
  repositories: [],
});

it("shows the selected run, line numbers, syntax tokens, path copying and the whole thread", async () => {
  const turnDiff = vi.fn(async (_thread: string, run: string) => patch("src/" + run + ".ts"));
  const threadDiff = vi.fn(async () => patch("all.ts"));
  const copy = vi.fn(async () => {});
  const { container } = render(<CheckpointPanel data={fixtureData({ turnDiff, threadDiff, copyMarkdownCode: copy })} thread={thread} initialRun="a" onClose={() => {}} />);
  expect(await screen.findByText("src/a.ts")).toBeTruthy();
  expect(screen.getByText("9")).toBeTruthy();
  expect(screen.getByText("12")).toBeTruthy();
  await waitFor(() => expect(container.querySelector(".hljs-keyword")?.textContent).toBe("const"));
  fireEvent.click(screen.getByText(labels.diffCopyPath));
  await waitFor(() => expect(copy).toHaveBeenCalledWith("src/a.ts"));
  pickOption(labels.diffThisTurn, labels.diffTurn.replace("{n}", "2"));
  expect(await screen.findByText("src/b.ts")).toBeTruthy();
  fireEvent.click(screen.getByText(labels.diffWholeThread));
  expect(await screen.findByRole("button", { name: /all\.ts/ })).toBeTruthy();
  expect(threadDiff).toHaveBeenCalledWith("t");
});

it("keeps large files collapsed and reads quoted paths, hunk counts and repository prefixes", async () => {
  const large = patch("long.ts", Array.from({ length: 301 }, (_, i) => "+" + i).join("\n"));
  render(<CheckpointPanel data={fixtureData({ threadDiff: async () => large })} thread={thread} initialRun={null} onClose={() => {}} />);
  fireEvent.click(await screen.findByText(labels.diffExpand));
  expect(screen.getByText("+300")).toBeTruthy();
  fireEvent.click(screen.getByText(labels.hideDiff));
  expect(screen.queryByText("+300")).toBeNull();
  const nested = { diff: "", repositories: [{ name: "repo", relativePath: "packages/lib", diff:
    'diff --git "a/\\355\\225\\234.ts" "b/\\355\\225\\234.ts"\n@@ -7 +2 @@\n---removed\n+++added\n\n[truncated]' }] };
  const result = parsePatch(nested, "fallback");
  expect(result.truncated).toBe(true);
  expect(result.files[0]).toMatchObject({ path: "packages/lib/한.ts", additions: 1, deletions: 1 });
});

it("shows affected files before dispatch, cancels, disables during runs, and hands off the receipt", async () => {
  const preview = { checkpointId: "parent", latestRunId: "b", files: ["later.ts", "src/a.ts"], possiblyCleaned: ["cache/"] };
  const revertTurn = vi.fn(async () => ({ requestId: "request" }));
  const started = vi.fn();
  const data = fixtureData({ previewRevert: async () => preview, revertTurn });
  const view = (busy: boolean) => <UndoTurn thread="t" run="a" data={data} isolated busy={busy} onStarted={started} />;
  const { rerender } = render(view(false));
  const open = () => fireEvent.click(screen.getByText(labels.undoTurn));
  open();
  expect(await screen.findByText("later.ts")).toBeTruthy();
  expect(screen.getByText("src/a.ts")).toBeTruthy();
  expect(screen.getByText("cache/")).toBeTruthy();
  fireEvent.click(screen.getByText(labels.cancel));
  expect(revertTurn).not.toHaveBeenCalled();
  open();
  await screen.findByRole("group");
  rerender(view(true));
  expect(screen.queryByRole("group")).toBeNull();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.undoTurn }).disabled).toBe(true);
  rerender(view(false)); open();
  fireEvent.click(within(await screen.findByRole("group")).getByText(labels.undoConfirm));
  await waitFor(() => expect(revertTurn).toHaveBeenCalledWith("t", "a", preview));
  await waitFor(() => expect(started).toHaveBeenCalledWith("request", false));
});

it("refreshes the conversation, changed files and Git status after a confirmed rewind", async () => {
  const stillHere = { id: "first", role: "assistant" as const, markdown: "Earlier answer", createdAt: "2026-12-01T09:00:00Z" };
  const before = { ...thread, title: "Checkpoint chat", worktreePath: "/fixture/worktree", messages: [stillHere,
    { ...stillHere, id: "last", runId: "b", markdown: "Latest answer" }], changes: [{ path: "later.ts", additions: 1, deletions: 0 }] };
  const after = { ...before, updatedAt: "after", messages: [stillHere], changes: [], checkpointTurns: [] };
  let restored = false;
  const threadGit = vi.fn(async () => ({ branch: "task", head: "1234567", remote: false, upstream: false, ahead: 0, behind: 0,
    isDefault: false, pr: null, prText: false, files: restored ? [] : ["later.ts"] }));
  const data = fixtureData({ listChatThreads: async () => [before], readChatThread: async () => restored ? after : before, threadGit,
    runGit: async () => ({ error: "nothing" }), previewRevert: async () => ({ checkpointId: "cp", latestRunId: "b", files: ["later.ts"] }),
    revertTurn: async () => ({ requestId: "receipt" }), revertStatus: async () => { restored = true; return { status: "restored" }; } });
  render(<App data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: before.title }));
  expect(await screen.findByText("Latest answer")).toBeTruthy();
  expect(await screen.findByText(labels.gitCommit)).toBeTruthy();
  const previousReads = threadGit.mock.calls.length;
  fireEvent.click(screen.getByText(labels.undoTurn));
  fireEvent.click(within(await screen.findByRole("group", { name: labels.undoConfirm })).getByText(labels.undoConfirm));
  expect(await screen.findByText(labels.undoDone)).toBeTruthy();
  expect(screen.queryByText("Latest answer")).toBeNull();
  expect(screen.getByText("Earlier answer")).toBeTruthy();
  expect(screen.queryByRole("region", { name: labels.changedFiles })).toBeNull();
  await waitFor(() => expect(threadGit.mock.calls.length).toBeGreaterThan(previousReads));
});

it("shows the restore receipt when a server refresh removes the last assistant message first", async () => {
  const before = { ...thread, title: "Last checkpoint", worktreePath: "/fixture/worktree",
    messages: [{ id: "last", role: "assistant" as const, runId: "b", markdown: "Latest answer", createdAt: "2026-12-01T09:00:00Z" }] };
  const after = { ...before, messages: [], checkpointTurns: [] };
  let restored = false;
  let notify: ((id: string) => void) | undefined;
  const revertStatus = vi.fn(async () => ({ status: restored ? "restored" as const : "pending" as const }));
  const data = fixtureData({
    listChatThreads: async () => [before], readChatThread: async () => restored ? after : before,
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: () => () => {},
      onQuestionsChanged: listener => { notify = listener; return () => {}; } },
    previewRevert: async () => ({ checkpointId: "cp", latestRunId: "b", files: ["later.ts"] }),
    revertTurn: async () => ({ requestId: "receipt" }), revertStatus,
  });
  render(<App data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: before.title }));
  fireEvent.click(await screen.findByText(labels.undoTurn));
  fireEvent.click(within(await screen.findByRole("group", { name: labels.undoConfirm })).getByText(labels.undoConfirm));
  await waitFor(() => expect(revertStatus).toHaveBeenCalledWith(before.id, "b", "receipt"));
  restored = true;
  await act(() => notify?.(before.id));
  expect(screen.queryByText("Latest answer")).toBeNull();
  expect(await screen.findByText(labels.undoDone)).toBeTruthy();
});

it("shows no diff, undo or changed-files UI for a plain chat with no project folder", async () => {
  const plain = { ...thread, id: "plain", title: "Morning planning", missingChanges: true, changes: [], checkpointTurns: [{ runId: "b", ordinal: 1 }],
    messages: [{ id: "q", role: "user" as const, markdown: "Help me plan today", createdAt: "2026-12-01T09:00:00Z" },
      { id: "last", role: "assistant" as const, runId: "b", markdown: "What are your priorities?", createdAt: "2026-12-01T09:00:01Z" }] };
  const data = fixtureData({ listChatThreads: async () => [plain], readChatThread: async () => plain, threadDiff: async () => patch("x.ts"),
    previewRevert: async () => ({ checkpointId: "cp", latestRunId: "b", files: [] }), revertTurn: async () => ({ requestId: "r" }), revertStatus: async () => ({ status: "restored" }) });
  render(<App data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: plain.title }));
  expect(await screen.findByText("What are your priorities?")).toBeTruthy();
  expect(screen.queryByText(labels.viewDiff)).toBeNull();
  expect(screen.queryByText(labels.undoTurn)).toBeNull();
  expect(screen.queryByText(labels.changesUnreadable)).toBeNull();
  expect(screen.queryByText(labels.undoReviewError)).toBeNull();
  expect(screen.queryByRole("region", { name: labels.changedFiles })).toBeNull();
});

it("rewinds a plain folder thread keeping its files and puts the prompt back in the composer", async () => {
  const ask = { id: "ask", role: "user" as const, markdown: "Rename the helper", runId: "b", createdAt: "2026-12-01T09:00:00Z" };
  const answer = { id: "last", role: "assistant" as const, runId: "b", markdown: "Renamed it.", createdAt: "2026-12-01T09:00:01Z" };
  const earlier = { id: "e", role: "assistant" as const, runId: "a", markdown: "Earlier answer", createdAt: "2026-12-01T08:00:00Z" };
  const folder = { ...thread, id: "folder", title: "Folder chat", projectId: "p", messages: [earlier, ask, answer], changes: [{ path: "a.ts", additions: 1, deletions: 0 }] };
  let rewound = false;
  const keepTurn = vi.fn(async () => ({ requestId: "keep-1" }));
  const revertTurn = vi.fn(async () => ({ requestId: "never" }));
  const data = fixtureData({ listChatThreads: async () => [folder], readChatThread: async () => rewound ? { ...folder, messages: [earlier], checkpointTurns: [] } : folder,
    listProjects: async () => [{ id: "p", title: "Repo", workspaceRoot: "/fixture/repo" }],
    previewRevert: async () => { throw new Error("a folder has no file restore"); }, revertTurn, keepTurn,
    revertStatus: async () => { rewound = true; return { status: "restored" }; } });
  render(<App data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: folder.title }));
  expect(await screen.findByText("Renamed it.")).toBeTruthy();
  fireEvent.click(screen.getAllByText(labels.undoTurn).at(-1)!);
  const group = await screen.findByRole("group", { name: labels.undoKeepConfirm });
  expect(within(group).queryByText(labels.undoConfirm)).toBeNull();
  fireEvent.click(within(group).getByText(labels.undoKeepConfirm));
  expect(await screen.findByText(labels.undoKeepDone)).toBeTruthy();
  expect(keepTurn).toHaveBeenCalledWith("folder", "b");
  expect(revertTurn).not.toHaveBeenCalled();
  await waitFor(() => expect((screen.getByLabelText(labels.talkToArca) as HTMLTextAreaElement).value).toBe("Rename the helper"));
});
