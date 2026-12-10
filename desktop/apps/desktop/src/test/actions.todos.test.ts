import { describe, expect, it } from "vitest";
import type { AskRow, KeptPromise } from "../data/actionsApi";
import type { MemoryIndex, MemoryPromise } from "../data/memory";
import { buildTodos, completedTodos, dueChip, groupTodos, ledger, snoozeTargets, streaks, weekDelta } from "../data/todos";

// Wednesday 2026-12-02, noon local time. The week runs Mon 11-30 to Sun 12-06.
const now = new Date(2026, 11, 2, 12, 0, 0);
const ms = (y: number, m: number, d: number) => new Date(y, m - 1, d, 12).getTime();
const promise = (id: string, extra: Partial<MemoryPromise> = {}): MemoryPromise => ({
  id, action: `Do ${id}`, promisorId: "me", beneficiaryId: "me", projectIds: [], status: "open",
  dueAt: null, dueLocalDate: null, dueTimezone: null, source: null, ...extra,
});
const index = (promises: MemoryPromise[]): MemoryIndex => ({
  ownerId: "me", promises, decisions: [],
  entries: [{ id: "hana", kind: "person", name: "Hana", lastAt: 1, role: null, org: null }, { id: "leo", kind: "person", name: "Leo", lastAt: 1, role: null, org: null }],
});
const ask = (id: string, extra: Partial<AskRow> = {}): AskRow => ({
  id, threadId: "t1", messageId: "m1", action: `Ask ${id}`, doneWhen: "", quote: "", state: "open", evidence: null, reason: null,
  dueLocalDate: null, createdAt: ms(2026, 12, 2), overdue: false, ...extra,
});

describe("grouping to-dos", () => {
  it("puts late, today, this week, later and snoozed in their own groups, most urgent first", () => {
    const todos = buildTodos({ now, asks: [ask("a-late", { dueLocalDate: "2026-12-01", overdue: true }), ask("a-next-week", { dueLocalDate: "2026-12-09" })], runs: [], index: index([
      promise("late-instant", { dueAt: ms(2026, 12, 1) }),
      promise("today", { dueLocalDate: "2026-12-02", dueTimezone: "Asia/Seoul" }),
      promise("friday", { dueLocalDate: "2026-12-04", dueTimezone: "Asia/Seoul" }),
      promise("sunday", { dueLocalDate: "2026-12-06", dueTimezone: "Asia/Seoul" }),
      promise("monday", { dueLocalDate: "2026-12-07", dueTimezone: "Asia/Seoul" }),
      promise("fresh", { source: { eventId: "e", channel: "recording", occurredAt: ms(2026, 12, 1), threadId: null, title: null, quote: "", before: "", after: "" } }),
      promise("stale"),
      promise("snoozed", { status: "snoozed", snoozeUntil: now.getTime() + 86_400_000 }),
      promise("done", { status: "done" }),
      promise("theirs", { promisorId: "hana", beneficiaryId: "me" }),
    ]) });
    const groups = groupTodos(todos, now);
    const ids = (g: keyof typeof groups) => groups[g].map((t) => t.id);
    expect(ids("overdue")).toEqual(["late-instant"]);
    expect(ids("today")).toEqual(["today", "fresh"]);
    expect(ids("week")).toEqual(["friday", "sunday"]);
    expect(ids("later")).toEqual(["monday", "stale"]);
    // Arca's own asks never sit in the person's dated groups.
    expect(ids("arca").sort()).toEqual(["a-late", "a-next-week"]);
    expect(ids("snoozed")).toEqual(["snoozed"]);
    // What others owe me and finished promises never show up as my to-dos.
    expect(todos.map((t) => t.id)).not.toContain("theirs");
    expect(todos.map((t) => t.id)).not.toContain("done");
  });

  it("marks a promise overdue once its calendar day has passed in its own zone, and not before", () => {
    const todos = buildTodos({ now, asks: [], runs: [], index: index([
      promise("yesterday", { dueLocalDate: "2026-12-01", dueTimezone: "Asia/Seoul" }),
      promise("tonight", { dueLocalDate: "2026-12-02", dueTimezone: "Asia/Seoul" }),
    ]) });
    const byId = Object.fromEntries(todos.map((t) => [t.id, t]));
    expect(byId.yesterday!.overdue).toBe(true);
    expect(byId.tonight!.overdue).toBe(false);
    expect(dueChip(byId.yesterday!, now)).toMatchObject({ kind: "late", days: 1 });
    expect(dueChip(byId.tonight!, now)).toMatchObject({ kind: "today" });
  });

  it("shows a run that needs you under Today and gives tracked asks a local snooze", () => {
    const run = { title: "Approve push", run: { runId: "r1", state: "awaitingApproval" as const, projectId: "p", threadId: null, createdAt: "", updatedAt: "2026-12-01T00:00:00Z", lastEventSequence: 1 } };
    const quiet = { ...run, run: { ...run.run, runId: "r2", state: "running" as const } };
    const todos = buildTodos({ now, asks: [ask("later-ask")], runs: [run, quiet], index: null, localSnooze: { "a:later-ask": now.getTime() + 3_600_000 } });
    expect(todos.map((t) => t.key)).toEqual(["a:later-ask", "r:r1"]);
    const groups = groupTodos(todos, now);
    expect(groups.snoozed.map((t) => t.id)).toEqual(["later-ask"]);
    expect(groups.today.map((t) => t.id)).toEqual(["r1"]);
  });

  it("offers snooze moments tomorrow 09:00, next Monday 09:00 and the 1st of next month", () => {
    const targets = snoozeTargets(now);
    expect(new Date(targets.tomorrow)).toEqual(new Date(2026, 11, 3, 9));
    expect(new Date(targets.nextWeek)).toEqual(new Date(2026, 11, 7, 9));
    expect(new Date(targets.nextMonth)).toEqual(new Date(2027, 0, 1, 9));
  });

  it("marks only typed to-dos as manual, so discard stays theirs", () => {
    const todos = buildTodos({ now, asks: [], runs: [], index: index([
      promise("typed", { beneficiaryId: "arca", todo: true }),
      promise("from-meeting", { promisorId: "me", beneficiaryId: "hana" }),
      promise("from-note", { beneficiaryId: "arca" }),
    ]) });
    const byId = Object.fromEntries(todos.map((t) => [t.id, t]));
    expect(byId.typed!.manual).toBe(true);
    expect(byId["from-meeting"]!.manual).toBe(false);
    expect(byId["from-note"]!.manual).toBe(false);
  });
});

describe("recently completed to-dos", () => {
  const kept = (id: string, extra: Partial<KeptPromise> = {}): KeptPromise => ({
    id, action: `Do ${id}`, closedAt: 1, byUser: true, withId: null, withName: null, arca: false, source: null, ...extra,
  });
  it("lists only typed to-dos, newest first, for reopen", () => {
    const rows = completedTodos([
      kept("meeting", { todo: false, closedAt: 300 }),
      kept("typed-old", { todo: true, closedAt: 100 }),
      kept("ask", { arca: true, closedAt: 200 }),
      kept("typed-new", { todo: true, closedAt: 400 }),
      kept("unmarked"),
    ]);
    expect(rows).toEqual([
      { id: "typed-new", title: "Do typed-new", closedAt: 400 },
      { id: "typed-old", title: "Do typed-old", closedAt: 100 },
    ]);
  });
});

describe("insights math", () => {
  it("counts what each person owes and is owed, late ones first", () => {
    const rows = ledger(index([
      promise("a", { beneficiaryId: "hana" }), promise("b", { beneficiaryId: "hana", dueAt: ms(2026, 12, 1) }),
      promise("c", { promisorId: "leo", beneficiaryId: "me" }), promise("self"), promise("done", { beneficiaryId: "hana", status: "done" }),
    ]), now);
    expect(rows).toEqual([
      { id: "hana", name: "Hana", iOwe: 2, owedToMe: 0, overdue: 1 },
      { id: "leo", name: "Leo", iOwe: 0, owedToMe: 1, overdue: 0 },
    ]);
  });

  it("compares this week so far with the same stretch of last week", () => {
    const delta = weekDelta({
      now, meetings: [ms(2026, 12, 1), ms(2026, 12, 2), ms(2026, 11, 24), ms(2026, 11, 25), ms(2026, 11, 26)], chats: [ms(2026, 11, 20)],
      kept: [{ id: "k", action: "x", closedAt: ms(2026, 12, 2), byUser: true, withId: null, withName: null, arca: false, source: null }],
      made: [ms(2026, 12, 2)],
    });
    // Last week's Thursday is beyond "the same stretch" (Mon to Wed noon), so only Tue and Wed count.
    expect(delta.meetings).toEqual({ now: 2, before: 2 });
    expect(delta.chats).toEqual({ now: 0, before: 0 });
    expect(delta.kept).toEqual({ now: 1, before: 0 });
    expect(delta.made).toEqual({ now: 1, before: 0 });
  });

  it("measures the streak up to today or yesterday and remembers the best", () => {
    const days = new Set(["2026-11-20", "2026-11-21", "2026-11-22", "2026-11-23", "2026-12-01", "2026-12-02"]);
    expect(streaks(days, "2026-12-02")).toEqual({ current: 2, best: 4 });
    expect(streaks(new Set(["2026-12-01"]), "2026-12-02")).toEqual({ current: 1, best: 1 });
    expect(streaks(new Set(["2026-11-29"]), "2026-12-02")).toEqual({ current: 0, best: 1 });
  });
});
