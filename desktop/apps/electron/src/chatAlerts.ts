// The private daemon emits metadata on stdout only for visible chat turns.
export type ChatSignal = { kind: "finished" | "question" | "refresh"; thread: string; id: string };

export function readChatSignal(line: string): ChatSignal | null {
  if (!line.startsWith("chat-event ")) return null;
  try {
    const s = JSON.parse(line.slice(11));
    if (!s || !["finished", "question", "refresh"].includes(s.kind) ||
      typeof s.thread !== "string" || !/^[a-f0-9]{64}$/i.test(s.thread) ||
      typeof s.id !== "string" || !s.id || s.id.length > 256) return null;
    return { kind: s.kind, thread: s.thread, id: s.id };
  } catch { return null; }
}

export function chatAlertCoordinator(host: {
  enabled(): boolean;
  focused(): boolean;
  badge(n: number): void;
  show(kind: "finished" | "question", open: () => void): void;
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
      if (s.kind !== "finished") host.refresh(s.thread);
      if (s.kind === "refresh") return;
      const key = JSON.stringify([s.kind, s.thread, s.id]);
      if (seen.has(key)) return;
      seen.add(key);
      if (seen.size > 1024) seen.delete(seen.values().next().value!);
      if (!host.enabled() || host.focused()) return;
      host.badge(++count);
      host.show(s.kind, () => host.open(s.thread));
    },
  };
}
