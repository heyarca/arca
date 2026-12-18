import type { AskRow, KeptPromise } from "./actionsApi";
import type { RunListItem, RunState } from "./harness";
import { entityName, isOverdue, type MemoryIndex, type MemoryPromise } from "./memory";

// What the person owes, in one list. Sources: promises from meetings and chats on the Brain ledger,
// Arca's tracked asks (promise keeper), the to-dos typed here, and runs that wait for an answer.
// Pure functions: the screen passes in what it read and the current time.

const DAY = 86_400_000;
export const NEW_WINDOW = 2 * DAY;
const NEEDS_YOU: readonly RunState[] = ["awaitingApproval", "needsReconciliation", "failed"];

export type Todo = {
  key: string;
  kind: "promise" | "ask" | "run";
  id: string;
  title: string;
  /** Due calendar day (local), YYYY-MM-DD. */
  dueDay: string | null;
  dueAt: number | null;
  overdue: boolean;
  /** Who the promise is for; null for Arca's asks and to-dos typed here. */
  person: string | null;
  threadId: string | null;
  /** The local meeting the promise was made in; its notes page is the backlink. */
  meetingId: string | null;
  /** Where it was said (meeting, email, chat…); null for to-dos typed here. */
  channel: string | null;
  sourceTitle: string | null;
  quote: string | null;
  capturedAt: number | null;
  snoozeUntil: number | null;
  /** A run's state in words ("Needs approval"); null for the rest. */
  note: string | null;
  /** A to-do typed here, so its row can offer discard. */
  manual: boolean;
};
export type TodoGroup = "overdue" | "today" | "week" | "later" | "snoozed" | "arca";
export const GROUPS: readonly TodoGroup[] = ["overdue", "today", "week", "later", "snoozed", "arca"];

/** A to-do this screen wrote that ended as done, so it can be reopened. */
export type CompletedTodo = { id: string; title: string; closedAt: number };

/** The typed to-dos among the kept promises, newest first. */
export function completedTodos(kept: KeptPromise[]): CompletedTodo[] {
  return kept
    .filter((k) => k.todo === true)
    .map((k) => ({ id: k.id, title: k.action, closedAt: k.closedAt }))
    .sort((a, b) => b.closedAt - a.closedAt);
}

export function localDay(date: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}`;
}
/** A YYYY-MM-DD day as a local Date at midnight. */
export function dayDate(day: string): Date {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y!, m! - 1, d!);
}
export function addDays(day: string, days: number): string {
  const date = dayDate(day);
  date.setDate(date.getDate() + days);
  return localDay(date);
}
/** The Sunday that ends the week (Monday first) holding `day`. */
export function weekEnd(day: string): string {
  return addDays(day, 6 - ((dayDate(day).getDay() + 6) % 7));
}
export function weekStart(day: string): string {
  return addDays(day, -((dayDate(day).getDay() + 6) % 7));
}

function dueDayOf(p: MemoryPromise): string | null {
  if (p.dueLocalDate) return p.dueLocalDate;
  return p.dueAt === null ? null : localDay(new Date(p.dueAt));
}

export type TodoInput = {
  index: MemoryIndex | null; asks: AskRow[]; runs: RunListItem[]; now: Date;
  /** Per-viewer snoozes for rows the daemon cannot snooze (asks, runs), by `Todo.key`. */
  localSnooze?: Record<string, number>;
  runTitle?: (item: RunListItem) => string;
  runNote?: (state: RunState) => string;
};

export function buildTodos({ index, asks, runs, now, localSnooze = {}, runTitle, runNote }: TodoInput): Todo[] {
  const todos: Todo[] = [];
  if (index) {
    for (const p of index.promises) {
      if (p.promisorId !== index.ownerId || (p.status !== "open" && p.status !== "snoozed")) continue;
      const mine = p.beneficiaryId === index.ownerId;
      todos.push({
        key: `p:${p.id}`, kind: "promise", id: p.id, title: p.action, dueDay: dueDayOf(p), dueAt: p.dueAt,
        overdue: isOverdue(p, now), person: mine ? null : entityName(index, p.beneficiaryId),
        threadId: p.source?.threadId ?? null, meetingId: p.source?.meetingId ?? null, channel: p.source?.channel ?? null,
        sourceTitle: p.source?.title ?? null, quote: p.source?.quote ?? null,
        capturedAt: p.source?.occurredAt ?? null, snoozeUntil: p.status === "snoozed" ? p.snoozeUntil ?? null : null, note: null,
        manual: p.todo === true,
      });
    }
  }
  for (const ask of asks) {
    if (ask.state !== "open" && ask.state !== "deferred") continue;
    const key = `a:${ask.id}`;
    todos.push({
      key, kind: "ask", id: ask.id, title: ask.action, dueDay: ask.dueLocalDate, dueAt: null, overdue: ask.overdue, person: null,
      threadId: ask.threadId, meetingId: null, channel: "chat", sourceTitle: null, quote: ask.quote || null, capturedAt: ask.createdAt, snoozeUntil: localSnooze[key] ?? null, note: null, manual: false,
    });
  }
  for (const item of runs) {
    if (!NEEDS_YOU.includes(item.run.state)) continue;
    const key = `r:${item.run.runId}`;
    todos.push({
      key, kind: "run", id: item.run.runId, title: runTitle?.(item) ?? item.title ?? item.run.runId, dueDay: null, dueAt: null,
      overdue: false, person: null, threadId: item.run.threadId, meetingId: null, channel: null, sourceTitle: null, quote: null,
      capturedAt: Date.parse(item.run.updatedAt) || null, snoozeUntil: localSnooze[key] ?? null,
      note: runNote?.(item.run.state) ?? null, manual: false,
    });
  }
  return todos;
}

export function groupOf(todo: Todo, now: Date): TodoGroup {
  if (todo.snoozeUntil !== null && todo.snoozeUntil > now.getTime()) return "snoozed";
  // Arca's own tracked asks ("Ask what's on your plate…") are its work, not the person's list.
  if (todo.kind === "ask") return "arca";
  const today = localDay(now);
  if (todo.overdue || (todo.dueDay !== null && todo.dueDay < today)) return "overdue";
  if (todo.dueDay === today) return "today";
  if (todo.dueDay !== null) return todo.dueDay <= weekEnd(today) ? "week" : "later";
  // No date: what just landed (a promise from the last two days, a run waiting on you) belongs to today.
  if (todo.kind === "run") return "today";
  return todo.capturedAt !== null && todo.capturedAt >= now.getTime() - NEW_WINDOW ? "today" : "later";
}

const sortKey = (todo: Todo) => todo.dueAt ?? (todo.dueDay ? dayDate(todo.dueDay).getTime() + DAY - 1 : Infinity);

export function groupTodos(todos: Todo[], now: Date): Record<TodoGroup, Todo[]> {
  const out: Record<TodoGroup, Todo[]> = { overdue: [], today: [], week: [], later: [], snoozed: [], arca: [] };
  for (const todo of todos) out[groupOf(todo, now)].push(todo);
  for (const group of GROUPS) {
    out[group].sort((a, b) => sortKey(a) - sortKey(b) || (b.capturedAt ?? 0) - (a.capturedAt ?? 0) || a.title.localeCompare(b.title));
  }
  return out;
}

/** How a due day reads on a row's chip: a relative word or a short date, and whether it is late. */
export function dueChip(todo: Todo, now: Date): { kind: "late" | "today" | "tomorrow" | "date"; days: number; day: string } | null {
  if (!todo.dueDay) return null;
  const today = localDay(now);
  const diff = Math.round((dayDate(todo.dueDay).getTime() - dayDate(today).getTime()) / DAY);
  if (diff < 0 || (diff === 0 && todo.overdue)) return { kind: "late", days: Math.max(-diff, 0), day: todo.dueDay };
  if (diff === 0) return { kind: "today", days: 0, day: todo.dueDay };
  if (diff === 1) return { kind: "tomorrow", days: 1, day: todo.dueDay };
  return { kind: "date", days: diff, day: todo.dueDay };
}

/** The moments the snooze menu offers: tomorrow 09:00 and next Monday 09:00. */
export function snoozeTargets(now: Date): { tomorrow: number; nextWeek: number; nextMonth: number } {
  const at = (day: string) => { const d = dayDate(day); d.setHours(9, 0, 0, 0); return d.getTime(); };
  const today = localDay(now);
  const monday = addDays(weekStart(today), 7);
  const month = new Date(now.getFullYear(), now.getMonth() + 1, 1);
  return { tomorrow: at(addDays(today, 1)), nextWeek: at(monday), nextMonth: at(localDay(month)) };
}

// ---------------------------------------------------------------------------
// Insights math
// ---------------------------------------------------------------------------

export type LedgerRow = { id: string; name: string; iOwe: number; owedToMe: number; overdue: number };

/** Open promises by the other person: what you owe them and what they owe you. */
export function ledger(index: MemoryIndex, now: Date): LedgerRow[] {
  const rows = new Map<string, LedgerRow>();
  for (const p of index.promises) {
    if (p.status !== "open" && p.status !== "snoozed") continue;
    const iOwe = p.promisorId === index.ownerId;
    const owed = p.beneficiaryId === index.ownerId;
    if (iOwe === owed) continue;
    const other = iOwe ? p.beneficiaryId : p.promisorId;
    const name = entityName(index, other);
    if (!name) continue;
    const row = rows.get(other) ?? { id: other, name, iOwe: 0, owedToMe: 0, overdue: 0 };
    if (iOwe) row.iOwe++; else row.owedToMe++;
    if (isOverdue(p, now)) row.overdue++;
    rows.set(other, row);
  }
  return [...rows.values()].sort((a, b) => b.overdue - a.overdue || b.iOwe + b.owedToMe - (a.iOwe + a.owedToMe) || a.name.localeCompare(b.name));
}

export type Delta = { now: number; before: number };
export type WeekDelta = { meetings: Delta; chats: Delta; kept: Delta; made: Delta };

/** This week so far against the same stretch of last week. */
export function weekDelta(input: {
  now: Date; meetings: number[]; chats: number[]; kept: KeptPromise[]; made: number[];
}): WeekDelta {
  const start = dayDate(weekStart(localDay(input.now))).getTime();
  const end = input.now.getTime();
  const lastStart = start - 7 * DAY;
  const lastEnd = end - 7 * DAY;
  const count = (times: number[]): Delta => ({
    now: times.filter((t) => t >= start && t <= end).length,
    before: times.filter((t) => t >= lastStart && t <= lastEnd).length,
  });
  return {
    meetings: count(input.meetings), chats: count(input.chats), made: count(input.made),
    kept: count(input.kept.map((k) => k.closedAt)),
  };
}

/** Days in a row with something done, ending today (or yesterday while today is still empty), and the best run. */
export function streaks(days: ReadonlySet<string>, today: string): { current: number; best: number } {
  let current = 0;
  let cursor = days.has(today) ? today : addDays(today, -1);
  while (days.has(cursor)) { current++; cursor = addDays(cursor, -1); }
  let best = 0;
  for (const day of days) {
    if (days.has(addDays(day, -1))) continue;
    let run = 0;
    for (let d = day; days.has(d); d = addDays(d, 1)) run++;
    best = Math.max(best, run);
  }
  return { current, best: Math.max(best, current) };
}

/** Counts by name, busiest first. */
export function topCounts(names: (string | null | undefined)[], limit: number): { name: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const name of names) if (name?.trim()) counts.set(name.trim(), (counts.get(name.trim()) ?? 0) + 1);
  return [...counts].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)).slice(0, limit);
}
