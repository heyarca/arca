import { useState } from "react";
import type { ChatThread, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

/// Notices above the composer for a run that needs the user: a paused queue, a turn that ignored Stop.
export function RunBanners({ data, thread, onChanged }: { data: DesktopData; thread: ChatThread; onChanged: () => void }) {
  const { t } = useLanguage();
  const [confirm, setConfirm] = useState(false);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const act = async (work: () => Promise<string | null>) => {
    setSaving(true);
    try { const text = await work(); setNote(text ? { ok: true, text } : null); }
    catch { setNote({ ok: false, text: t("runActionFailed") }); }
    setSaving(false);
    onChanged();
  };
  const held = Boolean(thread.queueHeld && thread.queuedRuns?.length && data.resumeChatQueue);
  const stuck = thread.stopUnresponsive && data.forceStopChatRun ? thread.stopUnresponsive : null;
  if (!held && !stuck && !note) return null;
  return <div className="run-banners">
    {held && <div className="run-banner" role="status">
      <span>{t("queuePaused")}</span>
      <button type="button" disabled={saving} onClick={() => void act(async () => { await data.resumeChatQueue!(thread.id); return null; })}>{t("queueResume")}</button>
    </div>}
    {stuck && <div className="run-banner" role="alert">
      <span>{t(confirm ? "forceStopConfirm" : "stopUnresponsive")}</span>
      {confirm ? <>
        <button type="button" disabled={saving} onClick={() => void act(async () => {
          const result = await data.forceStopChatRun!(thread.id, stuck);
          setConfirm(false);
          return result.outcome === "shared" ? t("forceStopShared") : result.outcome === "releasing" ? t("forceStopReleasing") : null;
        })}>{t("forceStop")}</button>
        <button type="button" disabled={saving} onClick={() => setConfirm(false)}>{t("cancel")}</button>
      </> : <button type="button" onClick={() => setConfirm(true)}>{t("forceStop")}</button>}
    </div>}
    {note && <p className="run-banner-note" role={note.ok ? "status" : "alert"}>{note.text}</p>}
  </div>;
}
