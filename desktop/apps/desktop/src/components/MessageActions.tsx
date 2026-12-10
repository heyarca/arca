import { useEffect, useRef, useState } from "react";
import type { DesktopData } from "../data/contract";
import { newNoteId } from "../data/myNotes";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

type SaveState = { status: "idle" | "saving" | "failed"; noteId: string | null } | { status: "saved"; noteId: string };

/// Copy the whole message, save a finished reply as one My Notes note, and fork the conversation
/// from a finished reply (T3 timeline actions). `onOpenNote` arrives only for a completed
/// assistant reply in a chat that can reach Memory; without it there is no Save button.
export function MessageActions({ text, data, onFork, onOpenNote }: {
  text: string;
  data: Pick<DesktopData, "copyMarkdownCode" | "myNotes">;
  onFork?: () => Promise<void>;
  onOpenNote?: (noteId: string) => void;
}) {
  const { t } = useLanguage();
  const [copy, setCopy] = useState<"copied" | "clipboardUnavailable" | null>(null);
  const [forking, setForking] = useState(false);
  const [save, setSave] = useState<SaveState>({ status: "idle", noteId: null });
  const noteWrite = useRef<{ id: string; pending: boolean } | null>(null);
  useEffect(() => {
    if (!copy) return;
    const timer = setTimeout(() => setCopy(null), 1800);
    return () => clearTimeout(timer);
  }, [copy]);
  const saveNote = async () => {
    if (!data.myNotes) return;
    // One note per reply: a repeat click after saving opens it instead of writing a second copy.
    if (save.status === "saved") { onOpenNote?.(save.noteId); return; }
    if (noteWrite.current?.pending) return;
    const attempt = noteWrite.current ??= { id: newNoteId(), pending: false };
    const noteId = attempt.id;
    attempt.pending = true;
    setSave({ status: "saving", noteId });
    try {
      await data.myNotes.save(noteId, text);
      setSave({ status: "saved", noteId });
    } catch {
      setSave({ status: "failed", noteId });
    } finally {
      attempt.pending = false;
    }
  };
  return <div className="message-actions" role="group" aria-label={t("messageActions")}>
    <button type="button" title={t("copyMessage")} aria-label={t("copyMessage")} onClick={async () => {
      try { await data.copyMarkdownCode(text); setCopy("copied"); } catch { setCopy("clipboardUnavailable"); }
    }}>{t("copyCode")}</button>
    {data.myNotes && onOpenNote && (save.status === "saved"
      ? <button type="button" title={t("noteOpenInMemoryTitle")} aria-label={t("noteOpenInMemoryTitle")}
          onClick={() => onOpenNote(save.noteId)}>{t("noteOpenInMemory")}</button>
      : <button type="button" title={t("noteSaveToNotes")} aria-label={t("noteSaveToNotes")} disabled={save.status === "saving"}
          onClick={() => void saveNote()}>{t("noteSaveShort")}</button>)}
    {onFork && <button type="button" title={t("forkFromHere")} aria-label={t("forkFromHere")} disabled={forking}
      onClick={async () => { setForking(true); try { await onFork(); } finally { setForking(false); } }}>{t("forkShort")}</button>}
    {copy && <small role="status">{t(copy)}</small>}
    {save.status === "saving" && <small role="status">{t("noteSaving")}</small>}
    {save.status === "saved" && <small role="status">{t("noteSavedToNotes")}</small>}
    {save.status === "failed" && <small role="alert">{t("noteSaveToNotesFailed")}</small>}
  </div>;
}
