// Unsent text outlives a reload (T3 drafts), and ⌘S sets a prompt aside to come back to.
const PREFIX = "arca.draft.";
const STASH = "arca.stash";
const MAX_DRAFT = 64 * 1024;
const MAX_STASH = 20;
const read = (key: string) => { try { return localStorage.getItem(key); } catch { return null; } };
const write = (key: string, value: string | null) => {
  try { if (value === null) localStorage.removeItem(key); else localStorage.setItem(key, value); } catch { /* the draft still lives in memory */ }
};

/** One chat screen's drafts. Typing only touches memory; the disk write waits for a pause so typing stays instant. */
export function createDrafts() {
  const kept = new Map<string, string>();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  const save = (scope: string) => {
    const text = kept.get(scope) ?? "";
    write(PREFIX + scope, text.trim() && text.length <= MAX_DRAFT ? text : null);
  };
  return {
    get: (scope: string): string => kept.get(scope) ?? read(PREFIX + scope) ?? "",
    set(scope: string, text: string) {
      kept.set(scope, text);
      clearTimeout(timers.get(scope));
      timers.set(scope, setTimeout(() => { timers.delete(scope); save(scope); }, 400));
    },
    /** Writes what is pending now (the screen is closing). */
    flush() {
      for (const [scope, timer] of timers) { clearTimeout(timer); save(scope); }
      timers.clear();
    },
  };
}

// Before clearing the composer, keep the original id until a server snapshot can
// prove delivery. This is a draft, never a queue to replay automatically.
const SENDING = "arca.sending.";
export const sendingDraft = {
  list(scope: string): Stashed[] {
    try {
      const value = JSON.parse(read(SENDING + scope) ?? "[]");
      // Older versions kept just one message per chat.
      return (Array.isArray(value) ? value : [value]).filter(row =>
        typeof row?.id === "string" && typeof row.text === "string");
    } catch { return []; }
  },
  begin(scope: string, row: Stashed) {
    try {
      const other = this.list(scope).filter(item => item.id !== row.id);
      localStorage.setItem(SENDING + scope, JSON.stringify([...other, row]));
      // An older debounced copy must not surface alongside an acknowledged message.
      localStorage.removeItem(PREFIX + scope);
      return true;
    } catch { return false; }
  },
  finish(scope: string, id: string) {
    const rows = this.list(scope);
    const remaining = rows.filter(row => row.id !== id);
    if (remaining.length !== rows.length) write(SENDING + scope, remaining.length ? JSON.stringify(remaining) : null);
  },
};

export type Stashed = { id: string; text: string };
export const stash = {
  list(): Stashed[] {
    try {
      const value: unknown = JSON.parse(read(STASH) ?? "[]");
      return Array.isArray(value) ? value.filter((s): s is Stashed => typeof s?.id === "string" && typeof s?.text === "string") : [];
    } catch { return []; }
  },
  add(text: string): Stashed[] {
    const next = [{ id: crypto.randomUUID(), text }, ...stash.list()].slice(0, MAX_STASH);
    write(STASH, JSON.stringify(next));
    return next;
  },
  remove(id: string): Stashed[] {
    const next = stash.list().filter((s) => s.id !== id);
    write(STASH, JSON.stringify(next));
    return next;
  },
};

/** One step through earlier prompts: `back` goes to an older one, `forward` to a newer one or the draft typed before. */
export type Recall = { index: number; draft: string };
export function stepRecall(history: string[], position: Recall | null, field: string, direction: "back" | "forward"):
  { text: string; position: Recall | null } | null {
  if (direction === "back") {
    const index = (position?.index ?? history.length) - 1;
    if (index < 0) return null;
    return { text: history[index]!, position: { index, draft: position?.draft ?? field } };
  }
  if (!position) return null;
  const index = position.index + 1;
  return index >= history.length ? { text: position.draft, position: null } : { text: history[index]!, position: { index, draft: position.draft } };
}
