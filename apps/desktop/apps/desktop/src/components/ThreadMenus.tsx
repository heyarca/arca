import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { chatAsText } from "../data/chatText";
import type { ChatThread, ThreadAction } from "../data/contract";
import type { useChat } from "../data/useChat";
import { canSnooze, hasUnseenCompletion, hasUnseenFailure, isSettled, isSnoozed, snoozePresets } from "../data/threadStatus";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

export type Chat = ReturnType<typeof useChat>;
export type Menu = { id: string; x: number; y: number };
/** `count` is null when the thread could not be read. */
export type Archiving = { id: string; count: number | null };
export type UndoLabel = "undoSettle" | "undoSnooze" | "undoArchive" | "undoUnpin";
export type RowState = {
  menu: Menu | null; setMenu: (menu: Menu | null) => void;
  renaming: string | null; setRenaming: (id: string | null) => void;
  confirming: string | null; setConfirming: (id: string | null) => void;
  /** Archive asks first when it would stop runs: the thread and how many. */
  archiving: Archiving | null; setArchiving: (value: Archiving | null) => void;
  /** Runs a sidebar action; with `undo`, a 5 s toast offers the inverse. */
  act: (thread: ChatThread, action: ThreadAction, undo?: { label: UndoLabel; inverse: ThreadAction }) => void;
  archive: (thread: ChatThread) => void;
  turnIntoProject: (thread: ChatThread) => void;
};

/** Arrow keys move between a menu's items (WAI-ARIA menu), Escape and an outside press close it. */
export function useMenu(setMenu: (menu: null) => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const onPointer = (event: PointerEvent) => { if (!ref.current?.contains(event.target as Node)) setMenu(null); };
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); setMenu(null); } };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("pointerdown", onPointer); window.removeEventListener("keydown", onKey); };
  }, [setMenu]);
  // A tall menu near the bottom edge moves up to stay on screen.
  useLayoutEffect(() => {
    const box = ref.current;
    if (!box) return;
    const rect = box.getBoundingClientRect();
    if (rect.bottom > window.innerHeight - 8) box.style.top = `${Math.max(8, window.innerHeight - 8 - rect.height)}px`;
  });
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...(ref.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(at + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length]?.focus();
  };
  return { ref, onKeyDown };
}

const clip = (text: string) => { void navigator.clipboard?.writeText(text).catch(() => undefined); };
const localInput = (date: Date) => {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
};

/** `stay`: the item opens a submenu or closes the menu itself once it is done. */
type Item = { key: StringKey; run: () => void; stay?: boolean } | "divider";

export function ThreadMenu({ chat, menu, rowState }: { chat: Chat; menu: Menu; rowState: RowState }) {
  const { t, lang } = useLanguage();
  const close = () => rowState.setMenu(null);
  const { ref, onKeyDown } = useMenu(rowState.setMenu);
  const [mode, setMode] = useState<"main" | "snooze">("main");
  const [custom, setCustom] = useState(() => localInput(new Date(Date.now() + 3_600_000)));
  const [handover, setHandover] = useState<"busy" | "threadTextFailed" | "clipboardUnavailable" | "recordingToolsShareFailed" | null>(null);
  const thread = (Array.isArray(chat.threads) ? chat.threads : []).find(({ id }) => id === menu.id)
    ?? (Array.isArray(chat.archived) ? chat.archived : []).find(({ id }) => id === menu.id);
  if (!thread) return null;
  const pick = (run: () => void) => () => { close(); run(); };
  const project = chat.projects.find(({ id }) => id === thread.projectId);
  const folder = thread.worktreePath ?? project?.workspaceRoot ?? null;
  const settled = isSettled(thread);
  const snoozed = isSnoozed(thread);
  const act = (action: ThreadAction, undo?: { label: UndoLabel; inverse: ThreadAction }) => rowState.act(thread, action, undo);
  // The list holds no messages, so the chat is read first; the menu closes once the text is handed over.
  const asText = (to: (text: string) => Promise<void>, refused: "clipboardUnavailable" | "recordingToolsShareFailed") => () => {
    if (handover === "busy") return;
    setHandover("busy");
    void chat.readThread(thread.id).then((full) => to(chatAsText(full, t)).then(close, () => setHandover(refused)), () => setHandover("threadTextFailed"));
  };
  const runId = thread.latestRun?.id;
  const items: Item[] = thread.archived
    ? [{ key: "threadUnarchive", run: () => act({ action: "unarchive" }) }]
    : [
      { key: "threadRename", run: () => rowState.setRenaming(thread.id) },
      thread.pinned
        ? { key: "threadUnpin", run: () => act({ action: "unpin" }, { label: "undoUnpin", inverse: { action: "pin" } }) }
        : { key: "threadPin", run: () => act({ action: "pin" }) },
      ...(thread.latestRun?.completedAt && !hasUnseenCompletion(thread) && !hasUnseenFailure(thread)
        ? [{ key: "threadMarkUnread" as const, run: () => act({ action: "mark_unread" }) }] : []),
      "divider",
      settled
        ? { key: "threadUnsettle", run: () => act({ action: "unsettle" }) }
        : { key: "threadSettle", run: () => act({ action: "settle", ...(runId && /^[\w.:-]{1,128}$/.test(runId) ? { expectedRunId: runId } : {}) },
          { label: "undoSettle", inverse: { action: "unsettle", restoreUnsettledAt: thread.unsettledAt ?? null } }) },
      ...(snoozed ? [{ key: "threadWake" as const, run: () => act({ action: "unsnooze" }) }]
        : canSnooze(thread) ? [{ key: "threadSnooze" as const, run: () => setMode("snooze"), stay: true }] : []),
      thread.autoSettle === false
        ? { key: "threadAutoSettleOn", run: () => act({ action: "auto_settle", enabled: true }) }
        : { key: "threadAutoSettleNever", run: () => act({ action: "auto_settle", enabled: false }) },
      "divider",
      { key: "threadRegenerateTitle", run: () => act({ action: "regenerate_title" }) },
      { key: "threadCopyText", run: asText(chat.copyText, "clipboardUnavailable"), stay: true },
      ...(chat.shareText ? [{ key: "threadShareText" as const, run: asText(chat.shareText, "recordingToolsShareFailed"), stay: true }] : []),
      { key: "threadCopyId", run: () => clip(thread.id) },
      ...(thread.branch ? [{ key: "threadCopyBranch" as const, run: () => clip(thread.branch!) }] : []),
      ...(folder ? [{ key: "threadCopyPath" as const, run: () => clip(folder) }] : []),
      ...(thread.pullRequest ? [{ key: "threadCopyLink" as const, run: () => clip(thread.pullRequest!.url) }] : []),
      ...(thread.branch && project?.canWorktree ? [{ key: "threadNewOnBranch" as const, run: () => {
        chat.newChatIn(project.id); chat.setWorkspace("worktree"); chat.setBaseRef(thread.branch!);
      } }] : []),
      ...(!project && chat.projectFromThread && thread.projectId ? [{ key: "threadToProject" as const, run: () => rowState.turnIntoProject(thread) }] : []),
      "divider",
      { key: "threadArchive", run: () => rowState.archive(thread) },
    ];
  const style = { top: menu.y, left: Math.min(menu.x, window.innerWidth - 220) };
  const label = t("threadActions").replace("{title}", thread.title || t("newChat"));
  if (mode === "snooze") {
    const presets = snoozePresets(new Date());
    const key = { "1h": "snooze1h", "3h": "snooze3h", tomorrow: "snoozeTomorrow", monday: "snoozeMonday" } as const;
    const snooze = (until: Date) => pick(() => act({ action: "snooze", until: until.toISOString() }, { label: "undoSnooze", inverse: { action: "unsnooze" } }))();
    const when = new Date(custom);
    return <div ref={ref} className="thread-menu" role="menu" aria-label={t("threadSnooze")} onKeyDown={onKeyDown} style={style}>
      {presets.map(({ id, until }) => <button key={id} type="button" role="menuitem" title={until.toLocaleString(lang)} onClick={() => snooze(until)}>{t(key[id as keyof typeof key])}</button>)}
      <hr role="separator" />
      <label className="thread-menu-custom">{t("snoozeCustomLabel")}
        <input type="datetime-local" value={custom} min={localInput(new Date())} onChange={(event) => setCustom(event.target.value)} />
      </label>
      <button type="button" role="menuitem" disabled={Number.isNaN(when.getTime()) || when.getTime() <= Date.now()} onClick={() => snooze(when)}>{t("snoozeSet")}</button>
    </div>;
  }
  return <div ref={ref} className="thread-menu" role="menu" aria-label={label} onKeyDown={onKeyDown} style={style}>
    {items.map((item, i) => item === "divider" ? <hr key={i} role="separator" />
      : <button key={item.key} type="button" role="menuitem" onClick={item.stay ? item.run : pick(item.run)}>{t(item.key)}</button>)}
    {handover && handover !== "busy" && <p role="alert">{t(handover)}</p>}
    <button type="button" role="menuitem" data-danger="true" onClick={pick(() => rowState.setConfirming(thread.id))}>{t("threadDelete")}</button>
  </div>;
}

/** A project's menu (T3's project row menu): rename, pin, icon, change folder, show in Finder, take off the list. */
export function ProjectMenu({ chat, menu, close, onRename, onRemove, onIcon }: {
  chat: Chat; menu: Menu; close: (menu: Menu | null) => void; onRename: (id: string) => void; onRemove: (id: string) => void;
  onIcon: (id: string) => void;
}) {
  const { t } = useLanguage();
  const { ref, onKeyDown } = useMenu(close);
  const project = chat.projects.find(({ id }) => id === menu.id);
  if (!project) return null;
  const id = project.id;
  const items = [
    chat.renameProject && { key: "projectRename" as const, run: () => onRename(id) },
    chat.updateProject && { key: project.pinned ? "projectUnpin" as const : "projectPin" as const, run: () => void chat.updateProject!(id, { pinned: !project.pinned }) },
    chat.updateProject && { key: "projectIconChange" as const, run: () => onIcon(id) },
    chat.moveProject && { key: "projectMove" as const, run: () => void chat.moveProject!(id) },
    chat.revealProject && { key: "projectReveal" as const, run: () => void chat.revealProject!(id).catch(() => undefined) },
  ].filter((item): item is NonNullable<typeof item> => Boolean(item));
  return <div ref={ref} className="thread-menu" role="menu" aria-label={t("projectActions").replace("{project}", project.title)} onKeyDown={onKeyDown}
    style={{ top: menu.y, left: Math.min(menu.x, window.innerWidth - 220) }}>
    {items.map((item) => <button key={item.key} type="button" role="menuitem" onClick={() => { close(null); item.run(); }}>{t(item.key)}</button>)}
    {chat.removeProject && <button type="button" role="menuitem" data-danger="true" onClick={() => { close(null); onRemove(id); }}>{t("projectRemove")}</button>}
  </div>;
}
