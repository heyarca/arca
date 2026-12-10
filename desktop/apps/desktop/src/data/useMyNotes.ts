import { useCallback, useEffect, useRef, useState } from "react";
import type { MyNoteRow, MyNotesData, NoteSorting } from "./myNotes";
import { pollWhileVisible } from "./visiblePolling";

/** Saves land this long after the last keystroke. */
export const SAVE_MS = 600;
/** A pause this long settles the note: indexed for search and queued for Arca to sort. */
export const SETTLE_MS = 4000;
const RETRY_MS = 2000;
const LIST_POLL_MS = 5000;

/** Nothing but markers and whitespace: such a note is never kept. */
export function isBlankNote(markdown: string): boolean {
  return markdown.replace(/\[[ x]\]|[#>*\-+|`\s]|^\d+\./gm, "").trim() === "";
}

/** The person's notes, newest first, with optimistic updates from the open editor. */
export function useMyNotes(api: MyNotesData | undefined) {
  const [rows, setRows] = useState<MyNoteRow[] | null>(null);
  const reload = useCallback(() => {
    if (!api) return;
    api.list().then(setRows, () => setRows((prev) => prev ?? []));
  }, [api]);
  useEffect(() => {
    if (!api) { setRows(null); return; }
    reload();
    const stop = pollWhileVisible(reload, LIST_POLL_MS, false);
    window.addEventListener("focus", reload);
    return () => { stop(); window.removeEventListener("focus", reload); };
  }, [api, reload]);
  const upsert = useCallback((row: MyNoteRow) => setRows((prev) => {
    const rest = (prev ?? []).filter((r) => r.id !== row.id);
    return [row, ...rest].sort((a, b) => b.updatedAt - a.updatedAt);
  }), []);
  const drop = useCallback((id: string) => setRows((prev) => prev?.filter((r) => r.id !== id) ?? prev), []);
  const setSorting = useCallback((id: string, sorting: NoteSorting) =>
    setRows((prev) => prev?.map((r) => (r.id === id ? { ...r, sorting } : r)) ?? prev), []);
  return { rows, reload, upsert, drop, setSorting };
}

export type SaveStatus = "idle" | "saving" | "saved" | "failed";

/**
 * Autosave for one open note. `change` takes a reader rather than the text, so the editor is
 * serialized once per pause, not on every keystroke. A note that was never more than blank is
 * never written; one emptied after it was saved is deleted. Leaving the note saves and settles
 * edits. Reading an existing note does not send it for sorting.
 */
export function useNoteAutosave(api: MyNotesData, id: string, initial: string | null, hooks: {
  onRow(row: MyNoteRow): void; onDeleted(): void; onSorting(sorting: NoteSorting): void;
}) {
  const [status, setStatus] = useState<SaveStatus>("idle");
  const pending = useRef<(() => string) | null>(null);
  const saved = useRef<string | null>(initial);
  const needsSettle = useRef(false);
  const timers = useRef<{ save?: ReturnType<typeof setTimeout>; settle?: ReturnType<typeof setTimeout> }>({});
  const alive = useRef(true);
  const hooksRef = useRef(hooks);
  hooksRef.current = hooks;
  const chain = useRef<Promise<void>>(Promise.resolve());

  const flush = useCallback((): Promise<void> => {
    chain.current = chain.current.then(async () => {
      const read = pending.current;
      if (!read) return;
      pending.current = null;
      const markdown = read();
      if (markdown === saved.current) return;
      if (isBlankNote(markdown)) {
        if (saved.current === null) return;
        await api.save(id, "").then(() => { saved.current = null; needsSettle.current = false; hooksRef.current.onDeleted(); }, () => { pending.current = () => markdown; });
        return;
      }
      if (alive.current) setStatus("saving");
      try {
        const row = await api.save(id, markdown);
        saved.current = markdown;
        needsSettle.current = true;
        if ("id" in row) hooksRef.current.onRow(row);
        if (alive.current) setStatus("saved");
      } catch {
        if (!pending.current) pending.current = () => markdown;
        if (alive.current) {
          setStatus("failed");
          clearTimeout(timers.current.save);
          timers.current.save = setTimeout(() => void flush(), RETRY_MS);
        }
      }
    });
    return chain.current;
  }, [api, id]);

  const settle = useCallback(async () => {
    clearTimeout(timers.current.settle);
    await flush();
    if (!needsSettle.current || pending.current || saved.current === null) return;
    needsSettle.current = false;
    try {
      const { sorting } = await api.settle(id);
      hooksRef.current.onSorting(sorting);
    } catch { needsSettle.current = true; }
  }, [api, id, flush]);

  const change = useCallback((read: () => string) => {
    pending.current = read;
    clearTimeout(timers.current.save);
    clearTimeout(timers.current.settle);
    timers.current.save = setTimeout(() => void flush(), SAVE_MS);
    timers.current.settle = setTimeout(() => void settle(), SETTLE_MS);
  }, [flush, settle]);

  useEffect(() => {
    alive.current = true;
    const t = timers.current;
    const leave = () => { void settle(); };
    window.addEventListener("pagehide", leave);
    return () => {
      alive.current = false;
      window.removeEventListener("pagehide", leave);
      clearTimeout(t.save);
      clearTimeout(t.settle);
      void settle();
    };
  }, [settle]);

  return { status, change, flush, settle, markSaved: (markdown: string) => { saved.current = markdown; } };
}
