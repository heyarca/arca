import { useCallback, useEffect, useRef, useState } from "react";
import type { AskRow, KeptPromise } from "./actionsApi";
import type { ChatThread, DesktopData } from "./contract";
import type { HarnessData, RunListItem } from "./harness";
import type { MeetingRow } from "./localMeetings";
import type { MemoryIndex } from "./memory";
import type { Todo } from "./todos";
import { pollWhileVisible } from "./visiblePolling";

// Everything the Actions place reads, in one place so the two halves share it. A source that is
// missing or fails is `null`; one still loading is `undefined`. Writes go through the daemon and
// are followed by a fresh read.

const SNOOZE_KEY = "arcaTodoSnooze";
const KEPT_WINDOW = 62 * 86_400_000;

function readSnooze(): Record<string, number> {
  try {
    const raw = JSON.parse(localStorage.getItem(SNOOZE_KEY) ?? "{}") as Record<string, unknown>;
    const now = Date.now();
    return Object.fromEntries(Object.entries(raw).filter((e): e is [string, number] => typeof e[1] === "number" && e[1] > now));
  } catch { return {}; }
}

export type ActionsSources = {
  index: MemoryIndex | null | undefined;
  asks: AskRow[] | null | undefined;
  runs: RunListItem[] | null | undefined;
  meetings: MeetingRow[] | null | undefined;
  threads: ChatThread[] | null | undefined;
  kept: KeptPromise[] | null | undefined;
  activityDays: string[] | null | undefined;
};

export function useActionsData(data: DesktopData, harness?: Pick<HarnessData, "listRuns">) {
  const api = data.actions;
  const [sources, setSources] = useState<ActionsSources>({
    index: undefined, asks: undefined, runs: undefined, meetings: undefined, threads: undefined, kept: undefined, activityDays: undefined,
  });
  const [localSnooze, setLocalSnooze] = useState(readSnooze);
  const alive = useRef(true);
  const reading = useRef(false);

  const reload = useCallback(async () => {
    if (reading.current) return;
    reading.current = true;
    const take = async <T,>(read: (() => Promise<T>) | undefined): Promise<T | null> => {
      try { return read ? await read() : null; } catch { return null; }
    };
    const now = Date.now();
    const [index, asks, runs, meetings, threads, kept, activityDays] = await Promise.all([
      take(data.memoryIndex ? () => data.memoryIndex!() : undefined),
      take(api ? () => api.asks() : undefined),
      take(harness ? () => harness.listRuns() : undefined),
      take(data.localMeetings ? () => data.localMeetings!.list().then((i) => i.meetings) : undefined),
      take(() => data.listChatThreads()),
      take(api ? () => api.kept(now - KEPT_WINDOW, now + 86_400_000) : undefined),
      take(data.chatActivityDays ? () => data.chatActivityDays!() : undefined),
    ]);
    reading.current = false;
    if (alive.current) setSources({ index, asks, runs, meetings, threads, kept, activityDays });
  }, [data, api, harness]);

  useEffect(() => {
    alive.current = true;
    const stop = pollWhileVisible(() => { void reload(); }, 20_000);
    return () => { alive.current = false; stop(); };
  }, [reload]);

  const snoozeLocal = useCallback((key: string, until: number | null) => {
    setLocalSnooze((current) => {
      const next = { ...current };
      if (until === null) delete next[key]; else next[key] = until;
      try { localStorage.setItem(SNOOZE_KEY, JSON.stringify(next)); } catch { /* per-viewer convenience only */ }
      return next;
    });
  }, []);

  /** Writes a finished to-do; the caller has already shown the check and waited out the undo. */
  const complete = useCallback(async (todo: Todo) => {
    if (!api) throw new Error("no actions api");
    if (todo.kind === "promise") await api.changePromise(todo.id, { action: "done" });
    else if (todo.kind === "ask" && todo.threadId) await api.actOnAsk(todo.threadId, todo.id, "done");
    await reload();
  }, [api, reload]);

  /** Takes a typed to-do off the list without a done or broken verdict. */
  const discard = useCallback(async (todo: Todo) => {
    if (!api) throw new Error("no actions api");
    await api.changePromise(todo.id, { action: "discard" });
    await reload();
  }, [api, reload]);

  /** Puts a completed typed to-do back on the list, same id and due day. */
  const reopen = useCallback(async (id: string) => {
    if (!api) throw new Error("no actions api");
    await api.changePromise(id, { action: "reopen" });
    await reload();
  }, [api, reload]);

  const snooze = useCallback(async (todo: Todo, until: number | null) => {
    if (todo.kind === "promise" && api) {
      await api.changePromise(todo.id, until === null ? { action: "wake" } : { action: "snooze", until });
      await reload();
    } else snoozeLocal(todo.key, until);
  }, [api, reload, snoozeLocal]);

  const add = useCallback(async (action: string, dueLocalDate: string | null) => {
    if (!api) throw new Error("no actions api");
    await api.addTodo({ commandId: crypto.randomUUID(), action, dueLocalDate });
    await reload();
  }, [api, reload]);

  return { ...sources, localSnooze, reload, complete, snooze, discard, reopen, add, canWrite: Boolean(api) };
}
