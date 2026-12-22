import { useMemo, useState } from "react";
import type { CaptainRun, CaptainTask, ChatProject, ChatThread, DesktopData, MapThread, ThreadMap, WorkKind } from "../data/contract";
import { overlapsOf, projectFor, refreshThreadMap, useThreadMap, type SplitProposal } from "../data/captain";
import { shortAgo } from "../data/threadCards";
import { modelShort } from "../data/worldAgents";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { clock, useNow } from "./ChatMotion";
import { Icon } from "./Icon";
import { KIND as STEP_KIND } from "./WorkLog";
import "../styles/captain.css";

const titleOf = (map: ThreadMap, id: string) => map.threads.find((t) => t.id === id)?.title || id.slice(0, 8);

/** Above the composer: another active thread works in this folder or on these files. */
export function OverlapBanner({ data, thread, map, onMoved, onOpen }: {
  data: DesktopData; thread: ChatThread; map: ThreadMap | null | undefined; onMoved: () => void; onOpen: (id: string) => void;
}) {
  const { t } = useLanguage();
  const [dismissed, setDismissed] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ ok: boolean; key: StringKey } | null>(null);
  const found = overlapsOf(map, thread.id);
  // "무시" hides it until the overlap changes (a new file or another thread).
  const key = (o: (typeof found)[number]) => o.other + ":" + o.kind + ":" + o.files.join(",");
  const shown = found.filter((o) => !dismissed.includes(key(o)));
  if (!map || shown.length === 0) return note ? <p className="overlap-note" role={note.ok ? "status" : "alert"}>{t(note.key)}</p> : null;
  const me = map.threads.find((x) => x.id === thread.id);
  const canMove = Boolean(data.moveThreadToWorktree && me && !me.ownWorktree && shown.some((o) => o.kind === "folder"));
  const act = async (work: () => Promise<unknown>, done: StringKey) => {
    setBusy(true); setNote(null);
    try { await work(); setNote({ ok: true, key: done }); } catch { setNote({ ok: false, key: "overlapActionFailed" }); }
    setBusy(false);
  };
  return <div className="overlap-banner" role="status" aria-live="polite">
    {shown.map((o) => <div key={key(o)} className="overlap-row">
      <Icon name="split" />
      <p>{t(o.kind === "folder" && o.files.length === 0 ? "overlapFolder" : "overlapFiles")
        .replace("{title}", titleOf(map, o.other)).replace("{files}", o.files.slice(0, 3).join(", ") + (o.files.length > 3 ? " …" : ""))}</p>
      <div className="overlap-actions">
        {canMove && o.kind === "folder" && <button type="button" disabled={busy} onClick={() => void act(async () => { await data.moveThreadToWorktree!(thread.id); onMoved(); }, "overlapMoved")}>{t("overlapMove")}</button>}
        {data.sendThreadNote && <button type="button" disabled={busy} onClick={() => void act(() => data.sendThreadNote!(o.other,
          t("overlapNoteText").replace("{title}", thread.title || t("newChat")).replace("{files}", o.files.join(", ") || t("overlapSameFolder")), thread.id), "overlapNotified")}>{t("overlapNotify")}</button>}
        <button type="button" onClick={() => onOpen(o.other)}>{t("overlapOpen")}</button>
        <button type="button" disabled={busy} onClick={() => setDismissed((d) => [...d, key(o)])}>{t("overlapIgnore")}</button>
      </div>
    </div>)}
    {note && <p className="overlap-note" role={note.ok ? "status" : "alert"}>{t(note.key)}</p>}
  </div>;
}

const STATUS_KEYS: Record<MapThread["status"], StringKey> = { working: "mapWorking", blocked: "mapBlocked", idle: "mapIdle" };

/** Above the main chat's composer, one line with how many other threads work, wait and collide. It opens to
 *  the threads and the splits still going; it starts closed, so the newest message keeps the room. */
export function ThreadMapPanel({ map, mainId, onOpen }: { map: ThreadMap | null | undefined; mainId: string; onOpen: (id: string) => void }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  if (!map) return null;
  const others = map.threads.filter((x) => x.id !== mainId);
  // A task has its card under the reply; its thread is among the others.
  const runs = (map.captain ?? []).filter((r) => r.mainThreadId === mainId && !r.replyId && r.tasks.some((x) => x.status === "waiting" || x.status === "running"));
  if (others.length === 0 && runs.length === 0) return null;
  const count = (s: MapThread["status"]) => others.filter((x) => x.status === s).length;
  const clashing = new Set(map.overlaps.flatMap((o) => o.threads));
  return <section className="thread-map" aria-label={t("mapTitle")}>
    <button type="button" className="thread-map-head" aria-expanded={open} onClick={() => setOpen(!open)}>
      <strong>{t("mapTitle")}</strong>
      {(["working", "blocked", "idle"] as const).map((s) => count(s) > 0 && <span key={s} className="map-chip" data-status={s}>{t(STATUS_KEYS[s])} {count(s)}</span>)}
      {map.overlaps.length > 0 && <span className="map-chip" data-status="overlap">{t("mapOverlaps")} {map.overlaps.length}</span>}
      <Icon name="chevron" />
    </button>
    {open && <ul className="thread-map-rows">
      {others.map((x) => <li key={x.id}>
        <button type="button" onClick={() => onOpen(x.id)}>
          <i className="map-dot" data-status={clashing.has(x.id) ? "overlap" : x.status} aria-hidden="true" />
          <span className="map-title">{x.title || t("newChat")}</span>
          <span className="map-meta">{[x.projectTitle, x.ownWorktree ? x.branch ?? t("mapWorktree") : t("mapFolder"), t(STATUS_KEYS[x.status])].filter(Boolean).join(t("actionsUi.separator"))}</span>
        </button>
      </li>)}
      {runs.map((r) => <li key={r.id} className="map-run"><span className="map-title">{r.title}</span>
        <span className="map-meta">{t("mapRunProgress").replace("{done}", String(r.tasks.filter((x) => x.status === "done").length)).replace("{total}", String(r.tasks.length))}</span></li>)}
    </ul>}
  </section>;
}

const TASK_KEYS: Record<CaptainTask["status"], StringKey> = {
  waiting: "taskWaiting", running: "taskRunning", done: "taskDone", failed: "taskFailed", stopped: "taskStopped",
};

/** Work a reply handed off. The whole card opens its thread, where the person can answer it or stop it. */
export function TaskCard({ task, onOpen }: { task: CaptainTask; onOpen: (id: string) => void }) {
  const { lang, t } = useLanguage();
  const running = task.status === "running";
  const now = useNow(running ? 1000 : 60_000);
  const state = running && task.needsYou ? "needsYou" : task.status;
  const started = Date.parse(task.startedAt ?? ""), ended = Date.parse(task.endedAt ?? "");
  const line: (string | null)[] = state === "needsYou" ? [t("needsYou")] : [t(TASK_KEYS[task.status])];
  if (state === "running") {
    if (!Number.isNaN(started)) line.push(clock(now - started));
    const step = task.step;
    if (step) line.push([STEP_KIND[step.type] ? t(STEP_KIND[step.type].label) : null, step.detail ?? step.title].filter(Boolean).join(" "));
  } else if (!Number.isNaN(ended)) {
    line.push(now - ended < 60_000 ? t("taskJustNow") : t("taskAgo").replace("{time}", shortAgo(ended, now, lang) ?? ""));
  }
  const body = <>
    {task.emoji && <span className="task-emoji" aria-hidden="true">{task.emoji}</span>}
    <span className="task-text">
      <strong>{task.title || t("taskUntitled")}</strong>
      <span className="task-state"><i aria-hidden="true" />{line.filter(Boolean).join(t("actionsUi.separator"))}</span>
    </span>
  </>;
  const id = task.threadId;
  return id ? <button type="button" className="task-card" data-status={state} onClick={() => onOpen(id)}>{body}<Icon name="chevron" /></button>
    : <div className="task-card" data-status={state}>{body}</div>;
}

export type MainChat = { mainId: string; mainProject: string | null; projects: readonly ChatProject[]; onStarted: () => void };

/** Under a reply of the main chat: a card for each task it handed off, or the split it proposes. It reads the
 *  map itself, so a task that takes a step draws its card again and not the messages. */
export function ReplyWork({ data, replyId, split, chat, onOpen }: {
  data: DesktopData; replyId: string; split?: SplitProposal; chat: MainChat; onOpen: (id: string) => void;
}) {
  const map = useThreadMap(data);
  // The daemon lists the newest first.
  const tasks = (map?.captain ?? []).filter((run) => run.replyId === replyId).reverse().flatMap((run) => run.tasks.map((task, i) => ({ key: `${run.id}:${i}`, task })));
  const cardId = `split-${replyId}`;
  return <>
    {tasks.length > 0 && <div className="task-cards">{tasks.map(({ key, task }) => <TaskCard key={key} task={task} onOpen={onOpen} />)}</div>}
    {split && <SplitCard data={data} split={split} cardId={cardId} chat={chat} models={map === undefined ? undefined : map?.models ?? {}}
      run={map?.captain?.find((run) => run.id === cardId)} />}
  </>;
}

const KIND_KEYS: Record<WorkKind, StringKey> = { routine: "splitKindRoutine", hard: "splitKindHard", ui: "splitKindUi" };

/** The captain's proposal: N threads with project, worktree and model. One click starts them. */
function SplitCard({ data, split, cardId, chat, models, run }: {
  data: DesktopData; split: SplitProposal; cardId: string; chat: MainChat;
  /** The daemon's choice for each kind of work; undefined until it is read. */
  models: ThreadMap["models"] | undefined; run?: CaptainRun;
}) {
  const { t } = useLanguage();
  const [state, setState] = useState<"idle" | "starting" | "failed">("idle");
  const parts = useMemo(() => split.tasks.map((part) => ({ part, project: projectFor(part.project, chat.projects, chat.mainProject), model: models?.[part.kind] })),
    [split, chat.projects, chat.mainProject, models]);
  const missing = models !== undefined && parts.some((p) => !p.project || !p.model);
  const approve = async () => {
    if (!data.startCaptainSplit || missing) return;
    setState("starting");
    try {
      await data.startCaptainSplit({ id: cardId, mainThreadId: chat.mainId, title: split.title, tasks: parts.map(({ part, project }) => ({
        title: part.title, task: part.task, projectId: project!.id, kind: part.kind, after: part.after })) });
      setState("idle");
      refreshThreadMap(data);
      chat.onStarted();
    } catch { setState("failed"); }
  };
  return <section className="split-card" aria-label={t("splitTitle")}>
    <h3><Icon name="split" />{split.title}</h3>
    <ol>{parts.map(({ part, project, model }, i) => {
      const done = run?.tasks[i];
      const name = done?.model ?? model?.model;
      return <li key={i} data-status={done?.status}>
        <div className="split-part-head"><b>{part.title}</b>{done && <span className="split-status">{t(done.status === "running" && done.needsYou ? "needsYou" : `split_${done.status}`)}</span>}</div>
        <p>{part.task.length > 220 ? part.task.slice(0, 220) + "…" : part.task}</p>
        <span className="split-meta">{[project?.title ?? t("splitNoProject"), t("splitNewWorktree"), name ? modelShort(name) : models && t("splitNoModel"), t(KIND_KEYS[part.kind]),
          part.after.length ? t("splitAfter").replace("{parts}", part.after.map((n) => String(n + 1)).join(", ")) : null].filter(Boolean).join(t("actionsUi.separator"))}</span>
        {done?.commit && <span className="split-meta">{t("splitCommit").replace("{commit}", done.commit)}</span>}
      </li>;
    })}</ol>
    {!run && <div className="split-actions">
      <button type="button" className="button primary" disabled={!models || missing || state === "starting" || !data.startCaptainSplit} onClick={() => void approve()}>
        {t(state === "starting" ? "splitStarting" : "splitApprove").replace("{count}", String(parts.length))}</button>
      <small>{t(missing ? "splitMissing" : "splitHint")}</small>
    </div>}
    {state === "failed" && <p className="chat-send-error" role="alert">{t("splitFailed")}</p>}
  </section>;
}
