import { useEffect, useRef, useState } from "react";
import type { useChat } from "../data/useChat";
import { isChatTurnInProgress } from "../data/useChat";
import type { RunListItem } from "../data/harness";
import { useCharacterId } from "../design/appearance";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { runStateKey } from "./runs/labels";

const returnWindow = 60_000;
type Worker = {
  id: string; title: string; status: StringKey; pose: "walking" | "home" | "sitting";
  since?: string | null; end?: string | null; thread?: string | null;
};

export function paradeWorkers(chat: ReturnType<typeof useChat>, runs: RunListItem[], now: number) {
  const workers = new Map<string, Worker>();
  const recent = (end?: string | null) => !!end && Date.parse(end) >= now - returnWindow;
  for (const { run, title } of runs) {
    const active = ["accepted", "queued", "running"].includes(run.state);
    if (!active && !(["failed", "succeeded"].includes(run.state) && recent(run.updatedAt))) continue;
    workers.set(run.threadId ?? run.runId, { id: run.runId, title: title || "", status: runStateKey[run.state],
      pose: active ? "walking" : run.state === "succeeded" ? "home" : "sitting",
      since: run.createdAt, end: active ? null : run.updatedAt });
  }
  const threads = new Map((Array.isArray(chat.threads) ? chat.threads : []).map(row => [row.id, row]));
  if (chat.detail) threads.set(chat.detail.id, { ...threads.get(chat.detail.id), ...chat.detail });
  for (const thread of threads.values()) {
    const active = isChatTurnInProgress(thread) || (chat.busy && thread.id === chat.selectedId);
    const finished = recent(thread.runCompletedAt);
    if (!active && !finished) continue;
    const failed = thread.status === "failed" || thread.status === "interrupted" || thread.status === "cancelled";
    const status = active ? (thread.status === "queued" ? "stateQueued" : thread.status === "waiting" ? "askNeedsYou" : "threadRunning")
      : failed ? "stateFailed" : "stateSucceeded";
    workers.set(thread.id, { id: thread.id, title: thread.title, status, pose: active ? "walking" : failed ? "sitting" : "home",
      since: thread.runStartedAt ?? (thread.id === chat.selectedId ? chat.pending?.createdAt : null),
      end: active ? null : thread.runCompletedAt, thread: thread.id });
  }
  for (const row of [...(chat.activity ?? []), ...(chat.pending?.activity ?? [])]) {
    if (row.type !== "subagent") continue;
    const failed = ["failed", "error", "cancelled", "interrupted"].includes(row.status ?? "");
    const done = failed || !!row.completedAt || ["completed", "succeeded"].includes(row.status ?? "");
    if (done && !recent(row.completedAt)) continue;
    workers.set(row.childThreadId ?? row.id, { id: row.childThreadId ?? row.id, title: String(row.detail || row.title || ""),
      status: done ? failed ? "stateFailed" : "stateSucceeded" : "threadRunning", pose: done ? failed ? "sitting" : "home" : "walking",
      since: row.startedAt, end: row.completedAt, thread: row.childThreadId ?? chat.selectedId });
  }
  return [...workers.values()];
}

function elapsed(worker: Worker, now: number) {
  if (!worker.since) return "";
  const seconds = Math.max(0, Math.floor(((worker.end ? Date.parse(worker.end) : now) - Date.parse(worker.since)) / 1000));
  return Number.isFinite(seconds) ? `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}` : "";
}

export function WorkerParade({ workers, onOpenChat, onOpenActions }: {
  workers: Worker[]; onOpenChat: (id: string) => void; onOpenActions: () => void;
}) {
  const { t } = useLanguage();
  const color = useCharacterId();
  const path = useRef<HTMLUListElement>(null);
  const [visible, setVisible] = useState(!document.hidden);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    let inView = true;
    const change = () => setVisible(inView && !document.hidden);
    const observer = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver(([entry]) => {
      inView = entry?.isIntersecting ?? false; change();
    });
    if (path.current) observer?.observe(path.current);
    document.addEventListener("visibilitychange", change);
    return () => { observer?.disconnect(); document.removeEventListener("visibilitychange", change); };
  }, []);
  useEffect(() => {
    if (!visible) return;
    const clock = window.setInterval(() => setNow(Date.now()), 5000);
    return () => clearInterval(clock);
  }, [visible]);
  return <ul className="quest-items worker-parade" ref={path} data-paused={!visible} aria-label={t("paradeExploring")}>
    {workers.map(worker => <li key={worker.id}>
      <button type="button" className="quest-item" data-pose={worker.pose}
        onClick={() => worker.thread ? onOpenChat(worker.thread) : onOpenActions()}>
        <span className="worker-path" aria-hidden="true"><span className="worker-walk"><ArcaPet size="nav" colorId={color} /></span>
          {worker.pose !== "walking" && <b>{worker.pose === "home" ? "✓" : "!"}</b>}</span>
        <span className="quest-item-text"><span className="quest-item-title" title={worker.title}>{worker.title || t(worker.status)}</span>
          <span className="quest-item-meta">{[t(worker.status), elapsed(worker, now)].filter(Boolean).join(" · ")}</span></span>
      </button>
    </li>)}
  </ul>;
}
