// The private daemon emits metadata on stdout for visible chat turns, for
// committed briefing messages, and for finished local meetings. Briefing
// events use the reserved thread id and a stable message id; chat events keep
// the 64-hex thread rule; a meeting event names its recording by UUID and
// carries the outcome. Only a briefing may carry the optional notify flag:
// false means the renderer still refreshes the thread (a cleared history,
// muted notifications) but the shell raises no OS alert and adds no badge.
export const BRIEFING_THREAD_ID = "arca-briefings";

export type ChatSignalKind = "finished" | "failed" | "approval" | "question" | "refresh" | "briefing" | "overdue" | "meeting";
/** How a background meeting finished; the shell keeps the alert text generic. */
export type MeetingOutcome = "notes" | "transcript" | "failed";
export type ChatSignal = { kind: ChatSignalKind; thread: string; id: string; notify?: boolean; outcome?: MeetingOutcome };

const MEETING_THREAD = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MEETING_OUTCOMES: MeetingOutcome[] = ["notes", "transcript", "failed"];

export function readChatSignal(line: string): ChatSignal | null {
  if (!line.startsWith("chat-event ")) return null;
  try {
    const s = JSON.parse(line.slice(11));
    const notifyOk = s && (s.notify === undefined || typeof s.notify === "boolean");
    if (!s || !["finished", "failed", "approval", "question", "refresh", "briefing", "overdue", "meeting"].includes(s.kind) || !notifyOk ||
      typeof s.thread !== "string" || typeof s.id !== "string" || !s.id || s.id.length > 256) return null;
    if (s.kind === "briefing") {
      if (s.thread !== BRIEFING_THREAD_ID) return null;
    } else if (s.kind === "meeting") {
      // A meeting event names the local recording (canonical UUID) and how it ended.
      if (s.notify !== undefined || !MEETING_THREAD.test(s.thread) || !MEETING_OUTCOMES.includes(s.outcome)) return null;
    } else {
      if (s.notify !== undefined) return null;
      if (!/^[a-f0-9]{64}$/i.test(s.thread)) return null;
    }
    return { kind: s.kind, thread: s.thread, id: s.id,
      ...(typeof s.notify === "boolean" ? { notify: s.notify } : {}),
      ...(s.kind === "meeting" && MEETING_OUTCOMES.includes(s.outcome) ? { outcome: s.outcome } : {}) };
  } catch { return null; }
}

export function chatAlertCoordinator(host: {
  enabled(): boolean;
  focused(): boolean;
  badge(n: number): void;
  show(kind: "finished" | "failed" | "approval" | "question" | "briefing" | "overdue" | "meeting", open: () => void, meeting?: MeetingOutcome): void;
  open(thread: string): void;
  /** A finished meeting opens the Library, not a chat thread. */
  openMeeting(id: string): void;
  refresh(thread: string): void;
}) {
  let count = 0;
  const seen = new Set<string>();
  return {
    clear() {
      count = 0;
      host.badge(0);
    },
    receive(s: ChatSignal) {
      // Refresh happens for every briefing event, muted or not: a cleared
      // history or a muted notification must still update the open view.
      if (s.kind !== "finished" && s.kind !== "meeting") host.refresh(s.thread);
      if (s.kind === "refresh") return;
      // The stable briefing message id is the dedupe key: a crash-replayed
      // event for a committed message never alerts twice. The daemon prints a
      // meeting line once per processing run, so a repeated line is a retry's
      // new outcome and alerts again.
      if (s.kind !== "meeting") {
        const key = JSON.stringify([s.kind, s.thread, s.id]);
        if (seen.has(key)) return;
        seen.add(key);
        if (seen.size > 1024) seen.delete(seen.values().next().value!);
      }
      if (s.notify === false) return;
      if (!host.enabled() || host.focused()) return;
      host.badge(++count);
      if (s.kind === "meeting") host.show(s.kind, () => host.openMeeting(s.thread), s.outcome);
      else host.show(s.kind, () => host.open(s.thread));
    },
  };
}
