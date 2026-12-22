// How the sidebar lays threads out: the main chat, one flat list of threads, and the shelves in History.
// Pure functions over the engine's shell fields, so the list, the ⌘1-9 jump order and the palette all
// agree on one order.
import type { ChatThread } from "./contract";
import { mainThreadId } from "./sidebarPrefs";
import { isListed, isSettled, isSnoozed, isWorking, threadStatus } from "./threadStatus";

const FORMER_TITLES = ["메인 관제", "main control", "main control tower"];

/** The daemon's reserved, read-only chat with the briefings from before Arca wrote in the main chat. */
export function isBriefingThread(thread: ChatThread) {
  return thread.briefing === true || thread.id === "arca-briefings";
}

/** The main chat, as the daemon marks it. The sidebar prefs hold the same answer until the list is here. */
export function isMainThread(thread: ChatThread) {
  return thread.isMain === true || thread.id === mainThreadId();
}

/** A chat titled like the main one, which made it that before the daemon kept the choice. */
export function titledMainThread(threads: ChatThread[]): ChatThread | undefined {
  return threads.find((thread) => {
    const title = thread.title.trim().toLocaleLowerCase();
    return !thread.archived && FORMER_TITLES.some((name) => title === name || title.startsWith(`${name} `) || title.startsWith(`${name}(`));
  });
}

/** Arca's own chats: neither can be renamed, settled or deleted. */
export const isBuiltIn = (thread: ChatThread) => isMainThread(thread) || isBriefingThread(thread);

export const timestamp = (thread: ChatThread) => Date.parse(thread.lastActivity ?? thread.updatedAt) || 0;
const newest = (a: ChatThread, b: ChatThread) => timestamp(b) - timestamp(a);
const byKey = (key: (thread: ChatThread) => string | null | undefined) => (a: ChatThread, b: ChatThread) => {
  const x = key(a), y = key(b);
  if (x && y) return x < y ? -1 : x > y ? 1 : newest(a, b);
  if (x) return -1;
  if (y) return 1;
  return newest(a, b);
};

/** One row per id, newest first; empty drafts and subagent/side-chat threads never list. */
export function visibleThreads(threads: ChatThread[]) {
  const unique = new Map<string, ChatThread>();
  for (const thread of [...threads].sort(newest)) {
    if (!isListed(thread)) continue;
    if ((thread.empty !== true || isWorking(thread) || isMainThread(thread)) && !unique.has(thread.id)) unique.set(thread.id, thread);
  }
  return [...unique.values()];
}

/** Card tier: the person is needed (0), an agent works (1), pinned (2), everything else (3). */
export function cardTier(thread: ChatThread) {
  const status = threadStatus(thread);
  if (status === "approval" || status === "input") return 0;
  if (status === "working" || status === "connecting") return 1;
  return thread.pinned ? 2 : 3;
}

/** The flat card order: waiting on the person, then working, then pinned (pin order), then newest first. */
export function sortCards(rows: ChatThread[]) {
  const pinOrder = byKey((thread) => thread.pinOrderKey);
  return [...rows].sort((a, b) => cardTier(a) - cardTier(b) || (cardTier(a) === 2 ? pinOrder(a, b) : newest(a, b)));
}

/** The sidebar's parts: the main chat, the threads in play, and the two shelves of History. */
export function groupThreads(threads: ChatThread[], now = Date.now()) {
  let main: ChatThread | undefined;
  const snoozed: ChatThread[] = [];
  const settled: ChatThread[] = [];
  const active: ChatThread[] = [];
  for (const thread of visibleThreads(threads.filter((row) => !row.archived))) {
    if (!main && isMainThread(thread)) main = thread;
    else if (isSettled(thread) || isBriefingThread(thread)) settled.push(thread);
    else if (isSnoozed(thread, now)) snoozed.push(thread);
    else active.push(thread);
  }
  snoozed.sort((a, b) => Date.parse(a.snoozedUntil ?? "") - Date.parse(b.snoozedUntil ?? ""));
  settled.sort((a, b) => (Date.parse(b.settledAt ?? "") || timestamp(b)) - (Date.parse(a.settledAt ?? "") || timestamp(a)));
  return { main, cards: sortCards(active), snoozed, settled };
}

/** Thread ids in the order the sidebar shows them (⌘1-9, ⇧⌘[ / ⇧⌘]), the main chat first. What is in History is not in it. */
export function sectionOrder(groups: ReturnType<typeof groupThreads>) {
  return [...(groups.main ? [groups.main] : []), ...groups.cards].map(({ id }) => id);
}

/** Projects to pick from: pinned ones first, then the project worked in most recently. */
export function projectOrder<P extends { id: string; pinned?: boolean }>(projects: P[], threads: ChatThread[]) {
  const latest = new Map<string, number>();
  for (const thread of threads) {
    if (thread.projectId) latest.set(thread.projectId, Math.max(latest.get(thread.projectId) ?? 0, timestamp(thread)));
  }
  return [...projects].sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (latest.get(b.id) ?? 0) - (latest.get(a.id) ?? 0));
}

// Order keys sort as plain strings (the engine compares them that way). `keyBetween` makes a key that
// sorts strictly between two others, so one drag writes one key (the fractional-indexing midpoint).
const DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

function midpoint(a: string, b: string | null): string {
  if (b !== null) {
    let n = 0;
    while ((a[n] ?? "0") === b[n]) n++;
    if (n > 0) return b.slice(0, n) + midpoint(a.slice(n), b.slice(n));
  }
  const from = a ? DIGITS.indexOf(a[0]!) : 0;
  const to = b !== null ? DIGITS.indexOf(b[0]!) : DIGITS.length;
  if (to - from > 1) return DIGITS[Math.round((from + to) / 2)]!;
  if (b !== null && b.length > 1) return b.slice(0, 1);
  return DIGITS[from]! + midpoint(a.slice(1), null);
}

/** A key strictly between `before` and `after` (null: no neighbour on that side). Keys never end in "0". */
export function keyBetween(before: string | null, after: string | null): string {
  if (before !== null && after !== null && before >= after) throw new Error("keys out of order");
  return midpoint(before ?? "", after);
}

/**
 * The order keys to write after moving `from` next to `to` inside one ordered group. Rows that already
 * sort correctly keep their key; a row without one (or out of order) gets a key after its neighbour,
 * so one drag writes a handful of keys, never the whole list.
 */
export function planReorder(rows: ChatThread[], from: string, to: string, edge: "before" | "after", keyOf: (thread: ChatThread) => string | null | undefined) {
  const moved = rows.find((row) => row.id === from);
  if (!moved || from === to) return [];
  const rest = rows.filter((row) => row.id !== from);
  const at = rest.findIndex((row) => row.id === to);
  if (at < 0) return [];
  const order = [...rest.slice(0, at + (edge === "after" ? 1 : 0)), moved, ...rest.slice(at + (edge === "after" ? 1 : 0))];
  const writes: { id: string; orderKey: string }[] = [];
  let previous: string | null = null;
  for (const [i, row] of order.entries()) {
    const own = keyOf(row) ?? null;
    const next = order.slice(i + 1).map((other) => keyOf(other) ?? null).find((value) => value !== null) ?? null;
    let key: string;
    if (row.id !== from && own && (previous === null || own > previous)) key = own;
    else key = keyBetween(previous, next !== null && (previous === null || next > previous) ? next : null);
    if (key !== own) writes.push({ id: row.id, orderKey: key });
    previous = key;
  }
  return writes;
}
