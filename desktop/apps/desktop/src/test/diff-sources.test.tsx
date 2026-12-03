import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CheckpointPanel } from "../components/CheckpointPanel";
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
