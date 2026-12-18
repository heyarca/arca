// What a sidebar row says about a thread, from the engine's shell fields (T3 Sidebar.logic.ts and
// threadSettled.ts). Every field is optional: a thread from an older cache or a phone chat has none
// of them and reads as a plain, seen, active thread.
import type { ChatThread } from "./contract";

export type ThreadStatus = "approval" | "input" | "working" | "connecting" | "failed" | "plan" | "completed";

const WORKING = new Set(["running", "working", "streaming", "busy", "waiting"]);
const CONNECTING = new Set(["preparing", "queued", "starting", "pending"]);
const ms = (value: string | null | undefined) => (value ? Date.parse(value) : NaN);

/** A subagent, side chat or workflow step lives inside its parent, never in the thread list. */
export function isListed(thread: Pick<ChatThread, "lineage">) {
  const lineage = thread.lineage;
  return !lineage || (lineage.relationshipToParent !== "subagent" && lineage.sideChat !== true && lineage.workflowStep !== true);
}

/** The run failed after the person last looked (a failed run with no visit counts as unseen). */
export function hasUnseenFailure(thread: ChatThread) {
  const run = thread.latestRun;
  if (run?.status !== "failed") return false;
  if (!thread.lastVisitedAt) return true;
  const failedAt = ms(run.completedAt ?? run.startedAt ?? run.requestedAt);
  const visitedAt = ms(thread.lastVisitedAt);
  return Number.isNaN(failedAt) || Number.isNaN(visitedAt) || failedAt > visitedAt;
}

/** A run finished after the last visit. Without any visit on record the thread is old news, not unread. */
export function hasUnseenCompletion(thread: ChatThread) {
  const run = thread.latestRun;
  if (!run?.completedAt || run.status === "interrupted" || run.status === "cancelled" || run.status === "failed") return false;
  const completedAt = ms(run.completedAt);
  if (Number.isNaN(completedAt) || !thread.lastVisitedAt) return false;
  const visitedAt = ms(thread.lastVisitedAt);
  return Number.isNaN(visitedAt) || completedAt > visitedAt;
}

export function threadStatus(thread: ChatThread): ThreadStatus | null {
  const request = thread.pendingRuntimeRequest;
  if (request && request.kind !== "auth_refresh") return request.kind === "user_input" ? "input" : "approval";
  const status = (thread.status ?? "").toLowerCase();
  if (WORKING.has(status) && thread.blockedOnThreadWait !== true) return "working";
  if (CONNECTING.has(status)) return "connecting";
  if (hasUnseenFailure(thread)) return "failed";
  if (thread.interactionMode === "plan" && thread.hasActionableProposedPlan && !WORKING.has(status)) return "plan";
  if (hasUnseenCompletion(thread)) return "completed";
  return null;
}

export const isWorking = (thread: ChatThread) => {
  const status = threadStatus(thread);
  return status === "working" || status === "connecting";
};

export const isSettled = (thread: ChatThread) => thread.settledOverride === "settled";

/**
 * Snoozed until its wake time, unless it asked for the person in the meantime: a new approval, a new
 * question or a new failure ends the snooze early (T3 threadRaisedHandWhileSnoozed).
 */
export function isSnoozed(thread: ChatThread, now = Date.now()) {
  const until = ms(thread.snoozedUntil);
  if (Number.isNaN(until) || until <= now) return false;
  const request = thread.pendingRuntimeRequest;
  if (request && request.kind !== "user_input" && request.kind !== "auth_refresh") return false;
  const snoozedAt = ms(thread.snoozedAt);
  if (request?.kind === "user_input") {
    const asked = ms(request.createdAt);
    if (Number.isNaN(snoozedAt) || Number.isNaN(asked) || asked > snoozedAt) return false;
  }
  if (thread.latestRun?.status === "failed") {
    const failedAt = ms(thread.latestRun.completedAt);
    if (Number.isNaN(snoozedAt) || (!Number.isNaN(failedAt) && failedAt > snoozedAt)) return false;
  }
  return true;
}

/** The next moment a snooze in the list ends, so a woken thread leaves the shelf on time. */
export function nextWake(threads: ChatThread[], now = Date.now()) {
  let next = Infinity;
  for (const thread of threads) {
    const until = ms(thread.snoozedUntil);
    if (!Number.isNaN(until) && until > now && until < next) next = until;
  }
  return next === Infinity ? null : next;
}

/** A thread that needs the person: the dock badge counts these. */
export function needsAttention(thread: ChatThread) {
  const status = threadStatus(thread);
  return status === "approval" || status === "input" || status === "failed" || status === "plan" || status === "completed";
}

/** A snooze can be set unless the thread is waiting on an approval or has a run about to start. */
export function canSnooze(thread: ChatThread) {
  const request = thread.pendingRuntimeRequest;
  return !(request && request.kind !== "user_input" && request.kind !== "auth_refresh") && !CONNECTING.has((thread.status ?? "").toLowerCase());
}

/** The preset wake times of the snooze menu, from `now`: in 1 and 3 hours, tomorrow 9:00, next Monday 9:00. */
export function snoozePresets(now: Date) {
  const at = (days: number, hour: number) => { const d = new Date(now); d.setDate(d.getDate() + days); d.setHours(hour, 0, 0, 0); return d; };
  const monday = at(((8 - now.getDay()) % 7) || 7, 9);
  return [
    { id: "1h", until: new Date(now.getTime() + 3_600_000) },
    { id: "3h", until: new Date(now.getTime() + 3 * 3_600_000) },
    { id: "tomorrow", until: at(1, 9) },
    { id: "monday", until: monday },
  ];
}
