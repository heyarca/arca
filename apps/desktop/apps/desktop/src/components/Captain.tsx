import { useMemo, useState } from "react";
import type { ChatProject, ChatProvider, ChatThread, DesktopData, MapThread, ThreadMap } from "../data/contract";
import { modelFor, overlapsOf, projectFor, type SplitKind, type SplitProposal } from "../data/captain";
import { modelShort } from "../data/worldAgents";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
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

/** The main chat's compact panel: active threads, what blocks them, which collide, and split runs. */
export function ThreadMapPanel({ map, mainId, onOpen }: { map: ThreadMap | null | undefined; mainId: string; onOpen: (id: string) => void }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(true);
  if (!map) return null;
  const others = map.threads.filter((x) => x.id !== mainId);
  const runs = (map.captain ?? []).filter((r) => r.mainThreadId === mainId && r.tasks.some((x) => x.status !== "done" && x.status !== "failed"));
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

const KIND_KEYS: Record<SplitKind, StringKey> = { routine: "splitKindRoutine", hard: "splitKindHard", ui: "splitKindUi" };

/** The captain's proposal: N threads with project, worktree and model. One click starts them. */
export function SplitCard({ data, split, cardId, mainId, mainProject, projects, providers, run, onStarted }: {
  data: DesktopData; split: SplitProposal; cardId: string; mainId: string; mainProject?: string | null;
  projects: readonly ChatProject[]; providers: readonly ChatProvider[];
  run?: NonNullable<ThreadMap["captain"]>[number]; onStarted: (threadIds: string[]) => void;
}) {
  const { t } = useLanguage();
  const [state, setState] = useState<"idle" | "starting" | "failed">("idle");
  const parts = useMemo(() => split.tasks.map((part) => ({ part, project: projectFor(part.project, projects, mainProject), model: modelFor(part.kind, providers) })), [split, projects, providers, mainProject]);
  const missing = parts.some((p) => !p.project || !p.model);
  const started = Boolean(run);
  const approve = async () => {
    if (!data.startCaptainSplit || missing) return;
    setState("starting");
    try {
      const { run } = await data.startCaptainSplit({ id: cardId, mainThreadId: mainId, title: split.title, tasks: parts.map(({ part, project, model }) => ({
        title: part.title, task: part.task, projectId: project!.id, provider: model!.provider, model: model!.model, after: part.after })) });
      setState("idle");
      onStarted(run.tasks.flatMap((x) => x.threadId ? [x.threadId] : []));
    } catch { setState("failed"); }
  };
  return <section className="split-card" aria-label={t("splitTitle")}>
    <h3><Icon name="split" />{split.title}</h3>
    <ol>{parts.map(({ part, project, model }, i) => {
      const done = run?.tasks[i];
      return <li key={i} data-status={done?.status}>
        <div className="split-part-head"><b>{part.title}</b>{done && <span className="split-status">{t(`split_${done.status}` as StringKey)}</span>}</div>
        <p>{part.task.length > 220 ? part.task.slice(0, 220) + "…" : part.task}</p>
        <span className="split-meta">{[project?.title ?? t("splitNoProject"), t("splitNewWorktree"), done?.model ? modelShort(done.model) : model ? modelShort(model.model) : t("splitNoModel"), t(KIND_KEYS[part.kind]),
          part.after.length ? t("splitAfter").replace("{parts}", part.after.map((n) => String(n + 1)).join(", ")) : null].filter(Boolean).join(t("actionsUi.separator"))}</span>
        {done?.commit && <span className="split-meta">{t("splitCommit").replace("{commit}", done.commit)}</span>}
      </li>;
    })}</ol>
    {!started && <div className="split-actions">
      <button type="button" className="button primary" disabled={missing || state === "starting" || !data.startCaptainSplit} onClick={() => void approve()}>
        {t(state === "starting" ? "splitStarting" : "splitApprove").replace("{count}", String(parts.length))}</button>
      <small>{t(missing ? "splitMissing" : "splitHint")}</small>
    </div>}
    {state === "failed" && <p className="chat-send-error" role="alert">{t("splitFailed")}</p>}
  </section>;
}
