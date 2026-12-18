import { useEffect, useRef, useState } from "react";
import type { LocalDetail, LocalMeetings, NoteProposal } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";

type Notice = { key: StringKey; error?: boolean } | null;

// The private daemon exposes fixed messages for recording actions. Never show a raw model error.
function failureCopy(error: unknown): StringKey {
  const message = error && typeof error === "object" && "message" in error ? error.message : null;
  switch (message) {
    case "a model task is already running":
    case "a recording action is already running": return "meetingActionsBusy";
    case "the recording changed; try again with its latest notes": return "meetingActionsChanged";
    case "these notes cannot be corrected on this Mac": return "meetingActionsSummarizeUnavailable";
    default: return "meetingCorrectNoteFailed";
  }
}

export function MeetingNoteCorrection({ api, detail, onSaved, settling }: {
  api: LocalMeetings; detail: LocalDetail;
  /** Re-reads the detail after a saved edit; `settling` stays true until that read lands. */
  onSaved: () => void; settling: boolean;
}) {
  const { t } = useLanguage();
  const meeting = detail.meeting;
  const revision = detail.actionRevision;
  const modal = useRef<HTMLDialogElement>(null);
  const request = useRef<HTMLTextAreaElement>(null);
  const undoing = useRef(false);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [proposal, setProposal] = useState<NoteProposal | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice>(null);
  // The revision the last applied correction produced; undo stays possible while it is current.
  const [applied, setApplied] = useState<string | null>(null);
  useEffect(() => { if (open) { modal.current?.showModal(); request.current?.focus(); } }, [open]);
  if (!api.correctNote || !api.applyNoteCorrection || !api.undoNoteCorrection || !detail.canCorrectNotes || !revision) return null;
  const close = () => { modal.current?.close(); };
  const propose = async () => {
    if (!draft.trim() || busy || !revision) return;
    setBusy(true);
    setNotice(null);
    try {
      const result = await api.correctNote!(meeting.id, { expectedRevision: revision, request: draft.trim() });
      if (result.changes.length === 0) {
        setProposal(null);
        setNotice({ key: "meetingCorrectNoteNoChange" });
      } else {
        setProposal(result);
      }
    } catch (error) {
      setNotice({ key: failureCopy(error), error: true });
    } finally {
      setBusy(false);
    }
  };
  const apply = async () => {
    if (!proposal || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const result = await api.applyNoteCorrection!(meeting.id, { revision: proposal.revision, edits: proposal.edits });
      setApplied(result.changed ? result.revision : revision);
      onSaved();
      setProposal(null);
      setDraft("");
      close();
      setNotice({ key: result.changed ? "meetingCorrectNoteApplied" : "meetingCorrectNoteNoChange" });
    } catch (error) {
      setNotice({ key: failureCopy(error), error: true });
    } finally {
      setBusy(false);
    }
  };
  const undo = async () => {
    const expected = detail.actionRevision;
    if (!expected || undoing.current) return;
    undoing.current = true;
    setNotice(null);
    try {
      await api.undoNoteCorrection!(meeting.id, { expectedRevision: expected });
      setApplied(null);
      onSaved();
      setNotice({ key: "meetingCorrectNoteUndone" });
    } catch (error) {
      setNotice({ key: failureCopy(error), error: true });
    } finally {
      undoing.current = false;
    }
  };
  const undoReady = detail.noteCorrectionUndoable || (!!applied && detail.actionRevision === applied);
  const sectionLabel = (section: NoteProposal["changes"][number]["section"], index: number) =>
    section === "summary" ? t("summary") : section === "decision" ? t("decisions")
      : meeting.notes?.topics[index]?.title || t("summary");
  return <>
    <button type="button" className="meeting-correction-open" disabled={settling} onClick={() => { setOpen(true); setNotice(null); }}>
      {t("meetingCorrectNote")}
    </button>
    {notice && !open && <p className="meeting-actions-status" role={notice.error ? "alert" : "status"}>{t(notice.key)}</p>}
    {undoReady && <button type="button" className="meeting-correction-open" disabled={settling} onClick={() => void undo()}>
      {t("meetingCorrectNoteUndo")}
    </button>}
    {open && <dialog ref={modal} className="meeting-speaker-dialog meeting-correction-dialog"
      aria-label={t("meetingCorrectNoteTitle")}
      onClose={() => { setOpen(false); setProposal(null); }}
      onCancel={(event) => { if (busy) event.preventDefault(); }}>
      <form onSubmit={(event) => { event.preventDefault(); void (proposal ? apply() : propose()); }}>
        <h3>{t("meetingCorrectNoteTitle")}</h3>
        <p className="meeting-correction-hint">{t("meetingCorrectNoteHint")}</p>
        {!proposal && <label>{t("meetingCorrectNoteRequest")}
          <textarea ref={request} rows={3} value={draft} maxLength={4096} disabled={busy} autoComplete="off"
            onChange={(event) => setDraft(event.currentTarget.value)} />
        </label>}
        {proposal && <div className="meeting-correction-changes">
          {proposal.changes.map((change, i) => <div className="meeting-correction-change" key={i}>
            <strong>{sectionLabel(change.section, change.index)}</strong>
            <p data-before>{change.before}</p>
            <p data-after>{change.after}</p>
          </div>)}
        </div>}
        {notice && <p role={notice.error ? "alert" : "status"}>{t(notice.key)}</p>}
        <div className="meeting-speaker-dialog-actions">
          <button type="button" disabled={busy} onClick={close}>{t("cancel")}</button>
          {proposal
            ? <button type="submit" className="meeting-speaker-save" disabled={busy}>{t("meetingCorrectNoteApply")}</button>
            : <button type="submit" className="meeting-speaker-save" disabled={busy || !draft.trim()}>{t("meetingCorrectNotePropose")}</button>}
        </div>
      </form>
    </dialog>}
  </>;
}
