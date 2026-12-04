import { useEffect, useRef, useState } from "react";
import type { AskAction, ChatAsk } from "../data/contract";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/ask-checklist.css";

const UNDO_MS = 5000;
const STATE_LABEL: Record<ChatAsk["state"], StringKey> = {
  open: "askStateOpen", kept: "askStateKept", deferred: "askStateDeferred", dropped: "askStateOpen",
};

/** What the person asked in this chat, above the composer: "3 asks · 1 done", opening to the list.
 *  A drop waits five seconds for Undo before it reaches the daemon. */
export function AskChecklist({ asks, act }: { asks: ChatAsk[]; act: (askId: string, action: AskAction) => Promise<void> }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [dropping, setDropping] = useState<ChatAsk | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const commit = useRef<(() => void) | null>(null);
  // A pending drop still goes through when the chat closes.
  useEffect(() => () => { if (timer.current) clearTimeout(timer.current); commit.current?.(); }, []);
  const shown = asks.filter(ask => ask.id !== dropping?.id);
  if (!shown.length && !dropping) return null;
  const done = shown.filter(ask => ask.state === "kept").length;
  async function run(id: string, action: AskAction) {
    setBusy(id); setFailed(false);
    try { await act(id, action); return true; } catch { setFailed(true); return false; } finally { setBusy(null); }
  }
  function drop(ask: ChatAsk) {
    commit.current?.();
    if (timer.current) clearTimeout(timer.current);
    const send = () => { commit.current = null; timer.current = null; setDropping(null); void run(ask.id, { action: "drop" }); };
    commit.current = send;
    timer.current = setTimeout(send, UNDO_MS);
    setDropping(ask);
  }
  function undo() {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null; commit.current = null; setDropping(null);
  }
  const hint = (ask: ChatAsk) => [
    ask.evidence && t("askEvidence").replace("{text}", ask.evidence),
    ask.reason && t("askReason").replace("{text}", ask.reason),
    ask.state === "open" && ask.missing && t("askMissing").replace("{text}", ask.missing),
  ].filter(Boolean).join("\n") || undefined;
  return <section className="ask-checklist" aria-label={t("asksSummary").replace("{count}", String(shown.length)).replace("{done}", String(done))}>
    {shown.length > 0 && <button type="button" className="ask-summary" aria-expanded={open} onClick={() => setOpen(was => !was)}>
      <span className="ask-meter" aria-hidden="true"><span style={{ width: `${Math.round(done / shown.length * 100)}%` }} /></span>
      {t("asksSummary").replace("{count}", String(shown.length)).replace("{done}", String(done))}
    </button>}
    {open && shown.length > 0 && <ul className="ask-items">{shown.map(ask => {
      const closed = ask.state === "kept";
      const note = hint(ask);
      return <li key={ask.id} data-state={ask.state} data-overdue={ask.overdue || undefined}>
        <span className="ask-dot" role="img" aria-label={t(STATE_LABEL[ask.state])} />
        {editing?.id === ask.id ? <form className="ask-edit" onSubmit={async event => {
          event.preventDefault();
          const text = editing.text.trim();
          if (text && await run(ask.id, { action: "edit", text })) setEditing(null);
        }}>
          <input aria-label={t("askEditLabel")} value={editing.text} maxLength={300} autoFocus
            onChange={event => setEditing({ id: ask.id, text: event.currentTarget.value })}
            onKeyDown={event => { if (event.key === "Escape") setEditing(null); }} />
          <button type="submit" disabled={busy === ask.id || !editing.text.trim()}>{t("askSave")}</button>
          <button type="button" onClick={() => setEditing(null)}>{t("askCancel")}</button>
        </form> : <span className="ask-text" title={note}>{ask.action}{note && <small>{note}</small>}</span>}
        {!closed && editing?.id !== ask.id && <span className="ask-actions">
          <button type="button" disabled={busy === ask.id} onClick={() => void run(ask.id, { action: "done" })}>{t("askDone")}</button>
          <button type="button" disabled={busy === ask.id} onClick={() => setEditing({ id: ask.id, text: ask.action })}>{t("askEdit")}</button>
          <button type="button" disabled={busy === ask.id} onClick={() => drop(ask)}>{t("askDrop")}</button>
        </span>}
      </li>;
    })}</ul>}
    {dropping && <p className="ask-undo" role="status">{t("askDropped").replace("{text}", dropping.action)}
      <button type="button" onClick={undo}>{t("askUndo")}</button></p>}
    {failed && <p className="ask-error" role="alert">{t("askActionFailed")}</p>}
  </section>;
}
