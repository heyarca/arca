import { useEffect, useRef, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

type SaveState = { status: "idle" | "saving" | "failed" } | { status: "saved"; noteId: string };

/** The note one reply saves to: the same reply always names the same note (64 hex digits, a valid note id). */
async function replyNoteId(noteKey: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(noteKey));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

/// Copy the whole message, save a finished reply as one My Notes note, and fork the conversation
/// from a finished reply (T3 timeline actions). `onOpenNote` arrives only for a completed
/// assistant reply in a chat that can reach Memory; without it there is no Save button.
export function MessageActions({ text, noteKey, data, onFork, onOpenNote }: {
  text: string;
  /** Names the reply (its thread and message) for Save. */
  noteKey: string;
  data: Pick<DesktopData, "copyMarkdownCode" | "myNotes">;
  onFork?: () => Promise<void>;
  onOpenNote?: (noteId: string) => void;
}) {
  const { t } = useLanguage();
  const [copy, setCopy] = useState<"copied" | "clipboardUnavailable" | null>(null);
  const [forking, setForking] = useState(false);
  const [save, setSave] = useState<SaveState>({ status: "idle" });
  const saving = useRef(false);
  useEffect(() => {
    if (!copy) return;
    const timer = setTimeout(() => setCopy(null), 1800);
    return () => clearTimeout(timer);
  }, [copy]);
  const saveNote = async () => {
    if (!data.myNotes) return;
    // One note per reply: a repeat click after saving opens it instead of writing a second copy.
    if (save.status === "saved") { onOpenNote?.(save.noteId); return; }
    if (saving.current) return;
    saving.current = true;
    setSave({ status: "saving" });
    try {
      const noteId = await replyNoteId(noteKey);
      // Saved on an earlier visit, or the first reply was lost: keep that note and any edits to it.
      const saved = await data.myNotes.read(noteId).then(() => true, (error: unknown) => {
        if ((error as { code?: unknown } | null)?.code === "notFound") return false;
        throw error;
      });
      if (!saved) await data.myNotes.save(noteId, text);
      setSave({ status: "saved", noteId });
    } catch {
      setSave({ status: "failed" });
    } finally {
      saving.current = false;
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
