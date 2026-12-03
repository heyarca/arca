import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CheckpointPanel, splitRows } from "../components/CheckpointPanel";
import type { ReviewSource } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const thread = { id: "t", title: "Test", createdAt: "", updatedAt: "", messages: [], checkpointTurns: [{ runId: "a", ordinal: 1 }] };
const patch = (path: string, title: string | null = null) => ({
  diff: "diff --git a/" + path + " b/" + path + "\n@@ -1 +1 @@\n-a\n+b", repositories: [], truncated: false, title, baseRef: null,
});

it("reads Uncommitted, the branch against its base and one commit at a time from the checkout", async () => {
  const first = "1".repeat(40), second = "2".repeat(40);
  const reviewDiff = vi.fn(async (_id: string, source: ReviewSource) =>
    source.kind === "commit" ? patch("c" + source.sha.slice(0, 1) + ".ts", "Subject " + source.sha.slice(0, 1))
      : patch(source.kind + ".ts", source.kind === "branch-range" ? "Changes vs main" : "Uncommitted"));
  const branchCommits = vi.fn(async () => ({ commits: [
    { sha: first, subject: "Newest", committedAt: "2026-12-02T00:00:00Z" },
    { sha: second, subject: "Older", committedAt: "2026-12-01T00:00:00Z" }], truncated: false }));
  render(<CheckpointPanel data={fixtureData({ threadDiff: async () => patch("all.ts"), reviewDiff, branchCommits })} thread={thread} initialRun={null} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.diffUncommitted }));
  expect(await screen.findByRole("button", { name: /working-tree\.ts/ })).toBeTruthy();
  expect(reviewDiff).toHaveBeenLastCalledWith("t", { kind: "working-tree" });
  fireEvent.click(screen.getByRole("button", { name: labels.diffBranch }));
  expect(await screen.findByRole("button", { name: /branch-range\.ts/ })).toBeTruthy();
  expect(screen.getByText("Changes vs main")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.diffCommits }));
  expect(await screen.findByRole("button", { name: /c1\.ts/ })).toBeTruthy();
  expect(screen.getByText("Subject 1")).toBeTruthy();
  fireEvent.change(screen.getByRole("combobox", { name: labels.diffCommits }), { target: { value: second } });
  expect(await screen.findByRole("button", { name: /c2\.ts/ })).toBeTruthy();
  expect(reviewDiff).toHaveBeenLastCalledWith("t", { kind: "commit", sha: second });
  expect(branchCommits).toHaveBeenCalledTimes(1);
});

it("says a branch without its own commits has none, and hides checkout sources a host cannot read", async () => {
  render(<CheckpointPanel data={fixtureData({ threadDiff: async () => patch("all.ts"), reviewDiff: async () => patch("x.ts"),
    branchCommits: async () => ({ commits: [], truncated: false }) })} thread={thread} initialRun={null} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.diffCommits }));
  expect(await screen.findByText(labels.diffNoCommits)).toBeTruthy();
  render(<CheckpointPanel data={fixtureData({ threadDiff: async () => patch("all.ts") })} thread={thread} initialRun={null} onClose={() => {}} />);
  expect(screen.getAllByRole("button", { name: labels.diffUncommitted })).toHaveLength(1);
});

it("shows split and unified views, hides whitespace, finds across files and comments on selected lines", async () => {
  const two = { diff: "diff --git a/a.ts b/a.ts\n@@ -1,2 +1,2 @@\n-let total = 1;\n+let total = 2;\n same\ndiff --git a/b.ts b/b.ts\n@@ -4 +4,2 @@\n ctx\n+total += 1;\n", repositories: [] };
  const threadDiff = vi.fn(async () => two);
  const onComment = vi.fn();
  const { container } = render(<CheckpointPanel data={fixtureData({ threadDiff })} thread={thread} initialRun={null} onClose={() => {}} onComment={onComment} />);
  await screen.findByRole("button", { name: /a\.ts/ });
  fireEvent.click(screen.getByRole("radio", { name: labels.diffSplit }));
  const paired = container.querySelector(".checkpoint-split[data-line]")!;
  expect([...paired.querySelectorAll(".checkpoint-side")].map(s => s.getAttribute("data-kind"))).toEqual(["-", "+"]);
  fireEvent.click(screen.getByRole("radio", { name: labels.diffUnified }));
  fireEvent.click(screen.getByRole("checkbox", { name: labels.diffHideWhitespace }));
  await waitFor(() => expect(threadDiff).toHaveBeenLastCalledWith("t", { ignoreWhitespace: true }));
  await screen.findByRole("button", { name: /a\.ts/ });
  const find = screen.getByRole("searchbox", { name: labels.diffFind });
  fireEvent.change(find, { target: { value: "total" } });
  expect(await screen.findByText("1/3")).toBeTruthy();
  expect(container.querySelectorAll(".checkpoint-file")).toHaveLength(2);
  fireEvent.keyDown(find, { key: "Enter" });
  expect(await screen.findByText("2/3")).toBeTruthy();
  fireEvent.change(find, { target: { value: "" } });
  const lines = [...container.querySelectorAll<HTMLElement>('.checkpoint-file[data-file="a.ts"] .checkpoint-line[data-line]')];
  const range = document.createRange();
  range.setStart(lines[1]!.querySelector("code")!, 0);
  range.setEnd(lines[2]!.querySelector("code")!, 1);
  document.getSelection()!.removeAllRanges();
  document.getSelection()!.addRange(range);
  fireEvent.mouseUp(lines[1]!.closest(".checkpoint-code")!);
  fireEvent.change(await screen.findByRole("textbox", { name: labels.diffCommentOn.replace("{where}", "lines 1–2") }), { target: { value: "Keep it at 1" } });
  fireEvent.click(screen.getByRole("button", { name: labels.diffCommentAdd }));
  expect(onComment).toHaveBeenCalledWith("a.ts lines 1–2\n```ts\n+let total = 2;\n same\n```\nKeep it at 1");
});

it("pairs removals with the additions after them for the split view", () => {
  const rows = splitRows([{ text: "@@ -1 +1 @@" }, { text: "-a", old: 1 }, { text: "-b", old: 2 }, { text: "+c", next: 1 }, { text: " d", old: 3, next: 2 }]);
  expect(rows.map(r => [r.meta ?? null, r.left?.text ?? null, r.right?.text ?? null])).toEqual([
    ["@@ -1 +1 @@", null, null], [null, "a", "c"], [null, "b", null], [null, "d", "d"]]);
});
