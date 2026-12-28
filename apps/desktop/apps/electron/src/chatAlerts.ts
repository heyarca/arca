// The private daemon emits metadata on stdout for visible chat turns, for
// messages Arca starts itself, and for finished local meetings. Chat events
// keep the 64-hex thread rule; an `arca` event names the main chat, which may
// also be an imported one, and its message; a meeting event names its
// recording by UUID and carries the outcome. A `briefing` event only says that
// the old Briefings chat changed and never alerts. Only these two kinds carry
// the notify flag: false on an `arca` event means the renderer still refreshes
// the thread, but the shell raises no OS alert and adds no badge.
export const BRIEFING_THREAD_ID = "arca-briefings";

export type ChatSignalKind = "finished" | "failed" | "approval" | "question" | "refresh" | "arca" | "briefing" | "overdue" | "meeting";
type AlertKind = Exclude<ChatSignalKind, "refresh" | "briefing">;
/** How a background meeting finished; the shell keeps the alert text generic. */
export type MeetingOutcome = "notes" | "transcript" | "failed" | "interrupted";
export type ChatSignal = { kind: ChatSignalKind; thread: string; id: string; notify?: boolean; outcome?: MeetingOutcome };

const MEETING_THREAD = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MEETING_OUTCOMES: MeetingOutcome[] = ["notes", "transcript", "failed", "interrupted"];
const CHAT_THREAD = /^[a-f0-9]{64}$/i;
const IMPORTED_THREAD = /^import:[a-zA-Z]+:[\w-]{1,96}$/;

export function readChatSignal(line: string): ChatSignal | null {
  if (!line.startsWith("chat-event ")) return null;
  try {
    const s = JSON.parse(line.slice(11));
    const notifyOk = s && (s.notify === undefined || typeof s.notify === "boolean");
    if (!s || !["finished", "failed", "approval", "question", "refresh", "arca", "briefing", "overdue", "meeting"].includes(s.kind) || !notifyOk ||
      typeof s.thread !== "string" || typeof s.id !== "string" || !s.id || s.id.length > 256) return null;
    if (s.kind === "briefing") {
      if (s.thread !== BRIEFING_THREAD_ID) return null;
    } else if (s.kind === "arca") {
      if (!CHAT_THREAD.test(s.thread) && !IMPORTED_THREAD.test(s.thread)) return null;
    } else if (s.kind === "meeting") {
      // A meeting event names the local recording (canonical UUID) and how it ended.
      if (s.notify !== undefined || !MEETING_THREAD.test(s.thread) || !MEETING_OUTCOMES.includes(s.outcome)) return null;
    } else {
      if (s.notify !== undefined) return null;
      if (!CHAT_THREAD.test(s.thread)) return null;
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
  show(kind: AlertKind, open: () => void, meeting?: MeetingOutcome): void;
  open(thread: string): void;
  /** A meeting alert opens a Library item or recording recovery. */
  openMeeting(id: string, outcome?: MeetingOutcome): void;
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
      // Also a muted message must show in the open view.
      if (s.kind !== "finished" && s.kind !== "meeting") host.refresh(s.thread);
      if (s.kind === "refresh" || s.kind === "briefing") return;
      // A meeting retry gets a new id. A duplicate of the same attempt does not.
      const key = JSON.stringify([s.kind, s.thread, s.id]);
      if (seen.has(key)) return;
      seen.add(key);
      if (seen.size > 1024) seen.delete(seen.values().next().value!);
      if (s.notify === false) return;
      if (!host.enabled() || host.focused()) return;
      host.badge(++count);
      if (s.kind === "meeting") host.show(s.kind, () => host.openMeeting(s.thread, s.outcome), s.outcome);
      else host.show(s.kind, () => host.open(s.thread));
    },
  };
}
