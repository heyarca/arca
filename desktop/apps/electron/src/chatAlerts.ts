// The private daemon emits metadata on stdout for visible chat turns and for
// committed briefing messages. Briefing events use the reserved thread id and
// a stable message id; every other kind keeps the 64-hex thread rule. Only a
// briefing may carry the optional notify flag: false means the renderer still
// refreshes the thread (a cleared history, muted notifications) but the shell
// raises no OS alert and adds no badge.
export const BRIEFING_THREAD_ID = "arca-briefings";

export type ChatSignalKind = "finished" | "failed" | "approval" | "question" | "refresh" | "briefing" | "overdue";
export type ChatSignal = { kind: ChatSignalKind; thread: string; id: string; notify?: boolean };

export function readChatSignal(line: string): ChatSignal | null {
  if (!line.startsWith("chat-event ")) return null;
  try {
    const s = JSON.parse(line.slice(11));
    const notifyOk = s && (s.notify === undefined || typeof s.notify === "boolean");
    if (!s || !["finished", "failed", "approval", "question", "refresh", "briefing", "overdue"].includes(s.kind) || !notifyOk ||
      typeof s.thread !== "string" || typeof s.id !== "string" || !s.id || s.id.length > 256) return null;
    if (s.kind === "briefing") {
      if (s.thread !== BRIEFING_THREAD_ID) return null;
    } else {
      if (s.notify !== undefined) return null;
      if (!/^[a-f0-9]{64}$/i.test(s.thread)) return null;
    }
    return { kind: s.kind, thread: s.thread, id: s.id, ...(typeof s.notify === "boolean" ? { notify: s.notify } : {}) };
  } catch { return null; }
}

export function chatAlertCoordinator(host: {
  enabled(): boolean;
  focused(): boolean;
  badge(n: number): void;
  show(kind: "finished" | "failed" | "approval" | "question" | "briefing" | "overdue", open: () => void): void;
  open(thread: string): void;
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
      if (s.kind !== "finished") host.refresh(s.thread);
      if (s.kind === "refresh") return;
      // The stable briefing message id is the dedupe key: a crash-replayed
      // event for a committed message never alerts twice.
      const key = JSON.stringify([s.kind, s.thread, s.id]);
      if (seen.has(key)) return;
      seen.add(key);
      if (seen.size > 1024) seen.delete(seen.values().next().value!);
      if (s.notify === false) return;
      if (!host.enabled() || host.focused()) return;
      host.badge(++count);
      host.show(s.kind, () => host.open(s.thread));
    },
  };
}
