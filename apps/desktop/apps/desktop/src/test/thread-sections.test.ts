import { expect, it } from "vitest";
import type { ChatThread } from "../data/contract";
import { cardTier, groupThreads, isMainThread, keyBetween, planReorder, projectOrder, sectionOrder, sortCards, titledMainThread } from "../data/threadSections";
import { canSnooze, hasUnseenCompletion, hasUnseenFailure, isSnoozed, needsAttention, threadStatus } from "../data/threadStatus";

const at = "2026-12-03T09:00:00Z";
const row = (id: string, extra: Partial<ChatThread> = {}): ChatThread => ({ id, title: id, createdAt: at, updatedAt: at, messages: [], ...extra });
const run = (status: string, completedAt: string | null = "2026-12-03T10:00:00Z") => ({ id: "r", status, completedAt });

it("reads the status pill from the engine's shell fields, most urgent first", () => {
  expect(threadStatus(row("a", { pendingRuntimeRequest: { kind: "command_approval" }, status: "running" }))).toBe("approval");
  expect(threadStatus(row("a", { pendingRuntimeRequest: { kind: "user_input" } }))).toBe("input");
  expect(threadStatus(row("a", { status: "running" }))).toBe("working");
  expect(threadStatus(row("a", { status: "running", blockedOnThreadWait: true }))).toBeNull();
  expect(threadStatus(row("a", { status: "starting" }))).toBe("connecting");
  expect(threadStatus(row("a", { latestRun: run("failed") }))).toBe("failed");
  expect(threadStatus(row("a", { latestRun: run("failed"), lastVisitedAt: "2026-12-03T11:00:00Z" }))).toBeNull();
  expect(threadStatus(row("a", { interactionMode: "plan", hasActionableProposedPlan: true, latestRun: run("completed"), lastVisitedAt: "2026-12-03T11:00:00Z" }))).toBe("plan");
  expect(threadStatus(row("a", { latestRun: run("completed"), lastVisitedAt: "2026-12-03T09:30:00Z" }))).toBe("completed");
  // Never visited, or visited after the run: nothing unread.
  expect(threadStatus(row("a", { latestRun: run("completed") }))).toBeNull();
  expect(threadStatus(row("a", { latestRun: run("completed"), lastVisitedAt: "2026-12-03T10:00:01Z" }))).toBeNull();
  expect(hasUnseenCompletion(row("a", { latestRun: run("cancelled"), lastVisitedAt: "2026-12-03T09:30:00Z" }))).toBe(false);
  expect(hasUnseenFailure(row("a", { latestRun: run("completed") }))).toBe(false);
  expect(needsAttention(row("a", { pendingRuntimeRequest: { kind: "user_input" } }))).toBe(true);
  expect(needsAttention(row("a", { status: "running" }))).toBe(false);
});

it("snoozes until the wake time and wakes early when the thread asks for the person", () => {
  const now = Date.parse("2026-12-03T12:00:00Z");
  const snoozed = { snoozedUntil: "2026-12-03T15:00:00Z", snoozedAt: "2026-12-03T11:00:00Z" };
  expect(isSnoozed(row("a", snoozed), now)).toBe(true);
  expect(isSnoozed(row("a", { ...snoozed, snoozedUntil: "2026-12-03T11:30:00Z" }), now)).toBe(false);
  expect(isSnoozed(row("a", { ...snoozed, pendingRuntimeRequest: { kind: "command_approval" } }), now)).toBe(false);
  // A question that was already open when snoozing stays snoozed; a new one wakes it.
  expect(isSnoozed(row("a", { ...snoozed, pendingRuntimeRequest: { kind: "user_input", createdAt: "2026-12-03T10:00:00Z" } }), now)).toBe(true);
  expect(isSnoozed(row("a", { ...snoozed, pendingRuntimeRequest: { kind: "user_input", createdAt: "2026-12-03T11:30:00Z" } }), now)).toBe(false);
  expect(isSnoozed(row("a", { ...snoozed, latestRun: run("failed", "2026-12-03T11:30:00Z") }), now)).toBe(false);
  expect(isSnoozed(row("a", { ...snoozed, latestRun: run("failed", "2026-12-03T10:30:00Z") }), now)).toBe(true);
  expect(canSnooze(row("a", { pendingRuntimeRequest: { kind: "command_approval" } }))).toBe(false);
  expect(canSnooze(row("a", { status: "running" }))).toBe(true);
});

it("lays threads out as one list: waiting on the person, working, pinned, then newest, with the main chat and the shelves apart", () => {
  const now = Date.parse("2026-12-03T12:00:00Z");
  const groups = groupThreads([
    row("pinned", { pinned: true, updatedAt: "2026-12-01T08:00:00Z" }),
    row("work", { status: "running", projectId: "p", updatedAt: "2026-12-02T08:00:00Z" }),
    row("ask", { pendingRuntimeRequest: { kind: "command_approval" }, projectId: "q", updatedAt: "2026-12-01T09:00:00Z" }),
    row("plain", { projectId: "p", updatedAt: "2026-12-03T08:00:00Z" }),
    row("later", { projectId: "p", updatedAt: "2026-12-03T10:00:00Z" }),
    row("snoozed", { projectId: "p", snoozedUntil: "2026-12-04T00:00:00Z", snoozedAt: at }),
    row("settled", { projectId: "p", settledOverride: "settled", settledAt: at }),
    row("child", { projectId: "p", lineage: { parentThreadId: "later", relationshipToParent: "subagent", rootThreadId: "later" } }),
    row("side", { projectId: "p", lineage: { parentThreadId: "later", relationshipToParent: null, rootThreadId: "later", sideChat: true } }),
    row("loose", { updatedAt: "2026-12-03T09:00:00Z" }),
    row("main", { isMain: true }),
    row("arca-briefings", { updatedAt: "2026-12-01T09:00:00Z" }),
  ], now);
  expect(groups.main?.id).toBe("main");
  expect(groups.cards.map(({ id }) => id)).toEqual(["ask", "work", "pinned", "later", "loose", "plain"]);
  expect(groups.snoozed.map(({ id }) => id)).toEqual(["snoozed"]);
  expect(groups.settled.map(({ id }) => id)).toEqual(["settled", "arca-briefings"]);
  expect(sectionOrder(groups)).toEqual(["main", "ask", "work", "pinned", "later", "loose", "plain"]);
});

it("knows the main chat by the daemon's mark, and its old title only to hand the choice over", () => {
  expect(isMainThread(row("a", { isMain: true }))).toBe(true);
  expect(isMainThread(row("a", { title: "메인 관제" }))).toBe(false);
  const rows = [row("old", { title: "메인 관제", archived: true }), row("other", { title: "Main controls" }), row("mine", { title: "메인 관제 (work)" })];
  expect(titledMainThread(rows)?.id).toBe("mine");
  expect(titledMainThread(rows.slice(0, 2))).toBeUndefined();
});

it("orders pinned cards by the engine's pin keys, keyed rows first", () => {
  const cards = sortCards([row("x", { pinned: true, pinOrderKey: "2" }), row("y", { pinned: true, pinOrderKey: "1" }), row("z", { pinned: true }), row("w")]);
  expect(cards.map(({ id }) => id)).toEqual(["y", "x", "z", "w"]);
  expect(cardTier(row("a", { status: "running", pinned: true }))).toBe(1);
});

it("orders projects pinned first, then by the newest thread in each", () => {
  const projects = [{ id: "a" }, { id: "b" }, { id: "c", pinned: true }, { id: "d" }];
  const threads = [row("1", { projectId: "a", updatedAt: "2026-12-01T00:00:00Z" }), row("2", { projectId: "b", updatedAt: "2026-12-03T00:00:00Z" })];
  expect(projectOrder(projects, threads).map(({ id }) => id)).toEqual(["c", "b", "a", "d"]);
});

it("makes a key strictly between two others", () => {
  const cases: [string | null, string | null][] = [[null, null], ["a", "b"], ["a", "a1"], ["a", "a0V"], ["aV", "b"], ["z", null], [null, "1"], ["V", "l"], ["zz", null]];
  for (const [before, after] of cases) {
    const key = keyBetween(before, after);
    if (before !== null) expect(key > before, `${before} < ${key}`).toBe(true);
    if (after !== null) expect(key < after, `${key} < ${after}`).toBe(true);
    expect(key.endsWith("0")).toBe(false);
  }
  let low: string | null = null;
  for (let i = 0; i < 40; i++) { const next = keyBetween(low, "b"); expect(next < "b" && (low === null || next > low)).toBe(true); low = next; }
  expect(() => keyBetween("b", "a")).toThrow();
});

it("plans the fewest key writes for a move and leaves a correct order behind", () => {
  const keyOf = (t: ChatThread) => t.activeOrderKey;
  const rows = [row("a", { activeOrderKey: "a" }), row("b", { activeOrderKey: "b" }), row("c", { activeOrderKey: "c" })];
  const writes = planReorder(rows, "c", "a", "before", keyOf);
  expect(writes).toHaveLength(1);
  expect(writes[0]!.id).toBe("c");
  expect(writes[0]!.orderKey < "a").toBe(true);
  // Rows without keys get keys after their neighbour, so the final order matches the drop.
  const loose = [row("a"), row("b"), row("c")];
  const plan = planReorder(loose, "a", "c", "after", keyOf);
  const keys = new Map(plan.map(({ id, orderKey }) => [id, orderKey]));
  const final = ["b", "c", "a"].map((id) => keys.get(id) ?? "");
  expect([...final].sort()).toEqual(final);
  expect(final.every(Boolean)).toBe(true);
  expect(planReorder(rows, "a", "a", "after", keyOf)).toEqual([]);
});

it("keeps the old briefings in History even when the list says they are empty", () => {
  const groups = groupThreads([row("arca-briefings", { empty: true }), row("draft", { empty: true })]);
  expect(groups.settled.map((thread) => thread.id)).toEqual(["arca-briefings"]);
  expect(groups.cards).toEqual([]);
});
