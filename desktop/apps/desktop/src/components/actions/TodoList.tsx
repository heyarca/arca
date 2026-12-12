import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";
import { locale } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { addDays, dueChip, groupTodos, GROUPS, localDay, snoozeTargets, weekEnd, type CompletedTodo, type Todo, type TodoGroup } from "../../data/todos";
import { ArcaPet } from "../ArcaPet";
import { Icon } from "../Icon";
import { Select, SelectItem } from "../Select";

/** How long a checked row waits, with Undo, before it is written. */
export const UNDO_MS = 4000;
const groupTitle = { overdue: "todoGroupOverdue", today: "todoGroupToday", week: "todoGroupWeek", later: "todoGroupLater", snoozed: "todoGroupSnoozed", arca: "todoGroupArca" } as const;
/** Groups that stay folded until opened: later-dated snoozes and Arca's own work. */
const FOLDED: readonly TodoGroup[] = ["snoozed", "arca"];

type RowState = "checking" | "leaving";
const dropKey = (rows: Record<string, RowState>, key: string) => Object.fromEntries(Object.entries(rows).filter(([k]) => k !== key));

export function TodoList({ todos, now, loaded, unavailable, canAdd, completed, onComplete, onSnooze, onDiscard, onReopen, onAdd, onOpen, onOpenMeeting, onOpenChat, meetingIds }: {
  todos: Todo[]; now: Date; loaded: boolean; unavailable: boolean; canAdd: boolean;
  /** Typed to-dos that ended as done recently; reopening restores the same row. */
  completed: CompletedTodo[];
  onComplete: (todo: Todo) => Promise<void>;
  onSnooze: (todo: Todo, until: number | null) => Promise<void>;
  onDiscard: (todo: Todo) => Promise<void>;
  onReopen: (id: string) => Promise<void>;
  onAdd: (text: string, dueLocalDate: string | null) => Promise<void>;
  onOpen: (todo: Todo) => void;
  /** The source chip: a meeting's notes page or a chat. */
  onOpenMeeting?: (meetingId: string) => void;
  onOpenChat?: (threadId: string) => void;
  /** The recordings that still exist; a to-do from one that was deleted keeps its chip but cannot open it. Unknown when absent. */
  meetingIds?: ReadonlySet<string> | null;
}) {
  const { lang, t } = useLanguage();
  const [rows, setRows] = useState<Record<string, RowState>>({});
  const [failed, setFailed] = useState(false);
  const [menu, setMenu] = useState<string | null>(null);
  const [unfolded, setUnfolded] = useState<ReadonlySet<TodoGroup>>(new Set());
  const [showCompleted, setShowCompleted] = useState(false);
  const [reopening, setReopening] = useState<string | null>(null);
  const timers = useRef(new Map<string, { timer: ReturnType<typeof setTimeout>; todo: Todo }>());
  const finish = useRef<(todo: Todo) => void>(() => {});
  const grouped = useMemo(() => groupTodos(todos, now), [todos, now]);
  const stateOf = useCallback((key: string) => rows[key], [rows]);
  // A completed row can come back through Reopen; forget that it was leaving once it is off the list.
  useEffect(() => {
    const live = new Set(todos.map((todo) => todo.key));
    setRows((r) => {
      const gone = Object.keys(r).filter((key) => r[key] === "leaving" && !live.has(key));
      return gone.length ? Object.fromEntries(Object.entries(r).filter(([key]) => !gone.includes(key))) : r;
    });
  }, [todos]);

  const commit = useCallback(async (todo: Todo) => {
    timers.current.delete(todo.key);
    setRows((r) => ({ ...r, [todo.key]: "leaving" }));
    try { await onComplete(todo); }
    catch {
      setFailed(true);
      setRows((r) => dropKey(r, todo.key));
    }
  }, [onComplete]);
  finish.current = (todo) => { void commit(todo); };

  const check = (todo: Todo) => {
    setFailed(false);
    setRows((r) => ({ ...r, [todo.key]: "checking" }));
    const timer = setTimeout(() => finish.current(todo), UNDO_MS);
    timers.current.set(todo.key, { timer, todo });
  };
  const undo = (todo: Todo) => {
    const pending = timers.current.get(todo.key);
    if (pending) clearTimeout(pending.timer);
    timers.current.delete(todo.key);
    setRows((r) => dropKey(r, todo.key));
  };
  // Leaving the screen with a check still waiting writes it now rather than dropping it.
  useEffect(() => () => {
    for (const { timer, todo } of timers.current.values()) { clearTimeout(timer); void onComplete(todo).catch(() => undefined); }
    timers.current.clear();
  }, [onComplete]);

  useEffect(() => {
    if (!menu) return;
    const close = (event: Event) => { if (!(event.target as HTMLElement | null)?.closest?.(".todo-menu, .todo-more")) setMenu(null); };
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") setMenu(null); };
    document.addEventListener("pointerdown", close);
    document.addEventListener("keydown", escape);
    return () => { document.removeEventListener("pointerdown", close); document.removeEventListener("keydown", escape); };
  }, [menu]);

  const dateText = (day: string) => new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", weekday: "short" }).format(new Date(`${day}T00:00`));
  const when = (time: number) => new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }).format(new Date(time));

  const snooze = async (todo: Todo, until: number | null) => {
    setMenu(null);
    setFailed(false);
    try { await onSnooze(todo, until); } catch { setFailed(true); }
  };

  const discard = async (todo: Todo) => {
    setMenu(null);
    setFailed(false);
    try { await onDiscard(todo); } catch { setFailed(true); }
  };

  const reopen = async (id: string) => {
    setFailed(false);
    setReopening(id);
    try { await onReopen(id); } catch { setFailed(true); } finally { setReopening(null); }
  };

  function chips(todo: Todo) {
    const chip = dueChip(todo, now);
    const out: { key: string; text: string; tone?: "late" }[] = [];
    if (todo.snoozeUntil !== null && todo.snoozeUntil > now.getTime()) out.push({ key: "snooze", text: t("todoSnoozedUntil").replace("{when}", when(todo.snoozeUntil)) });
    else if (chip) {
      const text = chip.kind === "late" ? (chip.days > 0 ? t("todoLateDays").replace("{count}", String(chip.days)) : t("todoLate"))
        : chip.kind === "today" ? t("todoDueToday") : chip.kind === "tomorrow" ? t("todoDueTomorrow") : dateText(chip.day);
      out.push({ key: "due", text, ...(chip.kind === "late" ? { tone: "late" as const } : {}) });
    }
    if (todo.kind === "ask") out.push({ key: "ask", text: t("todoFromArca") });
    if (todo.person) out.push({ key: "person", text: t("todoForPerson").replace("{name}", todo.person) });
    if (todo.note) out.push({ key: "note", text: todo.note });
    return out;
  }

  /** Where the to-do came from, as a chip: the meeting or chat when it can be opened, plain text otherwise. */
  function source(todo: Todo) {
    const title = todo.sourceTitle?.trim();
    const gone = Boolean(todo.meetingId && meetingIds && !meetingIds.has(todo.meetingId));
    const open = todo.meetingId && onOpenMeeting && !gone ? () => onOpenMeeting(todo.meetingId!)
      : todo.threadId && onOpenChat ? () => onOpenChat(todo.threadId!) : null;
    // A recording's promise may carry only the meeting's title (no id): still a meeting chip, just not a link.
    const kind = todo.meetingId || (todo.channel === "recording" && title) ? "meeting" : todo.channel === "email" ? "email" : todo.threadId ? "chat" : null;
    if (!kind || todo.kind === "run") return null;
    const label = title || t(kind === "meeting" ? "todoSourceMeeting" : kind === "email" ? "todoSourceEmail" : "todoSourceChat");
    const body = <><Icon name={kind === "meeting" ? "wave" : kind === "email" ? "note" : "chat"} /><span>{label}</span></>;
    return open
      ? <button type="button" className="todo-chip todo-source" title={t("todoSourceOpen").replace("{title}", label)} aria-label={t("todoSourceOpen").replace("{title}", label)} onClick={open}>{body}</button>
      : <span className="todo-chip todo-source" data-static>{body}</span>;
  }

  const targets = snoozeTargets(now);
  const total = todos.length - grouped.arca.length;
  const visibleGroups = GROUPS.filter((g) => grouped[g].length > 0);
  return (
    <div className="todos">
      <header className="actions-head"><h2>{t("todosTitle")}</h2></header>
      {canAdd && <QuickAdd now={now} onAdd={async (text, due) => { setFailed(false); try { await onAdd(text, due); return true; } catch { setFailed(true); return false; } }} />}
      {failed && <p className="todo-error" role="alert">{t("todoFailed")}</p>}
      {unavailable && <p className="todo-note" role="status">{t("todoUnavailable")}</p>}
      {!loaded && !unavailable && <p className="todo-note" role="status">{t("loading")}</p>}
      {loaded && !unavailable && total === 0 && <div className="todo-empty">
        <ArcaPet size="empty" /><h3>{t("todoEmptyTitle")}</h3><p>{t("todoEmptyHint")}</p>
      </div>}
      {visibleGroups.map((group: TodoGroup) => {
        const list = grouped[group];
        const folded = FOLDED.includes(group);
        const collapsed = folded && !unfolded.has(group);
        const title = t(groupTitle[group]);
        return <section key={group} className="todo-group" data-group={group} aria-label={t("todoListLabel").replace("{group}", title).replace("{count}", String(list.length))}>
          {folded
            ? <button type="button" className="todo-group-head todo-group-toggle" aria-expanded={!collapsed}
              onClick={() => setUnfolded((current) => { const next = new Set(current); if (!next.delete(group)) next.add(group); return next; })}>
              <span>{title}</span><span className="todo-count">{list.length}</span><Icon name="chevron" /></button>
            : <h3 className="todo-group-head"><span>{title}</span><span className="todo-count">{list.length}</span></h3>}
          {!collapsed && <ul className="todo-list">
            {list.map((todo) => {
              const state = stateOf(todo.key);
              const canCheck = todo.kind !== "run";
              return <li key={todo.key} className="todo-row" data-state={state} data-kind={todo.kind}>
                <div className="todo-row-inner">
                  {canCheck ? <button type="button" className="todo-check" aria-label={t("todoCheck").replace("{title}", todo.title)} aria-pressed={state === "checking" || undefined}
                    disabled={state === "leaving"} onClick={() => (state === "checking" ? undo(todo) : check(todo))}>
                    <span className="todo-ring" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="m6.5 12.5 3.8 3.8 7.2-8" /></svg></span>
                  </button> : <span className="todo-run" aria-hidden="true"><Icon name="bolt" /></span>}
                  <div className="todo-body">
                    <button type="button" className="todo-title" aria-label={t("todoOpenSource")} title={todo.quote ?? t("todoOpenSource")} onClick={() => onOpen(todo)}>{todo.title}</button>
                    {state === "checking" ? <span className="todo-meta"><span className="todo-chip" data-tone="done">{t("todoDoneNote")}</span></span>
                      : <span className="todo-meta">{chips(todo).map((chip) => <span key={chip.key} className="todo-chip" data-tone={chip.tone}>{chip.text}</span>)}{source(todo)}</span>}
                  </div>
                  {state === "checking" ? <button type="button" className="todo-undo" onClick={() => undo(todo)}>{t("todoUndo")}</button>
                    : <button type="button" className="todo-more" aria-label={t("todoMoreActions").replace("{title}", todo.title)} aria-haspopup="menu" aria-expanded={menu === todo.key}
                      onClick={() => setMenu(menu === todo.key ? null : todo.key)}><Icon name="more" /></button>}
                  {menu === todo.key && <div className="todo-menu" role="menu">
                    {group === "snoozed" ? <button type="button" role="menuitem" onClick={() => void snooze(todo, null)}>{t("todoWake")}</button> : <>
                      <button type="button" role="menuitem" onClick={() => void snooze(todo, targets.tomorrow)}>{t("todoSnoozeTomorrow")}</button>
                      <button type="button" role="menuitem" onClick={() => void snooze(todo, targets.nextWeek)}>{t("todoSnoozeWeek")}</button>
                      <button type="button" role="menuitem" onClick={() => void snooze(todo, targets.nextMonth)}>{t("todoSnoozeMonth")}</button></>}
                    {todo.manual && <button type="button" role="menuitem" data-tone="danger" onClick={() => void discard(todo)}>{t("todoDiscard")}</button>}
                  </div>}
                </div>
              </li>;
            })}
          </ul>}
        </section>;
      })}
      {completed.length > 0 && <section className="todo-group" data-group="completed"
        aria-label={t("todoListLabel").replace("{group}", t("todoGroupCompleted")).replace("{count}", String(completed.length))}>
        <button type="button" className="todo-group-head todo-group-toggle" aria-expanded={showCompleted} onClick={() => setShowCompleted((v) => !v)}>
          <span>{t("todoGroupCompleted")}</span><span className="todo-count">{completed.length}</span><Icon name="chevron" /></button>
        {showCompleted && <ul className="todo-list">
          {completed.map((row) => <li key={row.id} className="todo-row" data-kind="done">
            <div className="todo-row-inner">
              <span className="todo-run" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="m6.5 12.5 3.8 3.8 7.2-8" /></svg></span>
              <span className="todo-body">
                <span className="todo-title">{row.title}</span>
                <span className="todo-meta"><span className="todo-chip" data-tone="done">{t("todoDoneNote")}</span></span>
              </span>
              <button type="button" className="todo-reopen" disabled={reopening === row.id} onClick={() => void reopen(row.id)}>{t("todoReopen")}</button>
            </div>
          </li>)}
        </ul>}
      </section>}
    </div>
  );
}

function QuickAdd({ now, onAdd }: { now: Date; onAdd: (text: string, due: string | null) => Promise<boolean> }) {
  const { t } = useLanguage();
  const [text, setText] = useState("");
  const [due, setDue] = useState<"today" | "tomorrow" | "week" | "none">("none");
  const [busy, setBusy] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const value = text.trim();
    if (!value || busy) return;
    const today = localDay(now);
    const day = due === "today" ? today : due === "tomorrow" ? addDays(today, 1) : due === "week" ? weekEnd(today) : null;
    setBusy(true);
    const ok = await onAdd(value, day);
    setBusy(false);
    if (ok) setText("");
  };
  return <form className="todo-add" onSubmit={(event) => void submit(event)}>
    <input value={text} maxLength={300} placeholder={t("todoAddPlaceholder")} aria-label={t("todoAddPlaceholder")} onChange={(event) => setText(event.target.value)} />
    <Select className="todo-add-due" aria-label={t("todoDueLabel")} selectedKey={due} onSelectionChange={(key) => setDue(key as typeof due)}>
      <SelectItem id="none">{t("todoDueNone")}</SelectItem><SelectItem id="today">{t("todoDueToday")}</SelectItem>
      <SelectItem id="tomorrow">{t("todoDueTomorrow")}</SelectItem><SelectItem id="week">{t("todoDueWeek")}</SelectItem>
    </Select>
    <button type="submit" className="todo-add-button" disabled={!text.trim() || busy}>{t("todoAdd")}</button>
  </form>;
}
