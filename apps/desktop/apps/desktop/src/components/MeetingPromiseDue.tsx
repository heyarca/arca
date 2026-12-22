import { useEffect, useRef, useState } from "react";
import type { LocalDetail, LocalMeeting, LocalMeetings, PromiseStateHead } from "../data/localMeetings";
import { dayLabel } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";

type Notice = { key: StringKey; error?: boolean } | null;

// Fixed daemon messages, mapped like the other meeting tools.
function failureCopy(error: unknown): StringKey {
  const message = error && typeof error === "object" && "message" in error ? error.message : null;
  switch (message) {
    case "the promise changed; reopen the meeting and try again":
    case "the recording changed; try again with its latest notes": return "meetingActionsChanged";
    case "a closed promise keeps its deadline": return "meetingDueSaveFailed";
    case "this promise is not in the saved Memory": return "meetingDueSaveFailed";
    default: return "meetingDueSaveFailed";
  }
}

/** Open and snoozed promises are still owed, so their deadline can be corrected; closed ones keep theirs. */
export function dueEditable(head: PromiseStateHead | undefined): head is PromiseStateHead {
  return head?.status === "open" || head?.status === "snoozed";
}

/** The due date a receipted promise is tracked against: the ledger, not the note. */
export function effectiveDue(promiseStates: LocalDetail["promiseStates"], receipt: string | null | undefined) {
  const head = receipt ? promiseStates?.[receipt] : undefined;
  return { head, due: head?.dueLocalDate };
}

/** The meeting as it is shared, printed and copied: each receipted promise carries its ledger deadline. */
export function withEffectiveDues(meeting: LocalMeeting, promiseStates: LocalDetail["promiseStates"]): LocalMeeting {
  if (!meeting.notes || !promiseStates) return meeting;
  return { ...meeting, notes: { ...meeting.notes, promises: meeting.notes.promises.map((p) => {
    const { head } = effectiveDue(promiseStates, p.receipt);
    return head ? { ...p, due: head.dueLocalDate } : p;
  }) } };
}

/** When a to-do is due. While it is still owed, the date opens its correction. */
export function MeetingPromiseDue({ api, detail, receipt, noted, onSaved, settling }: {
  api: LocalMeetings; detail: LocalDetail; receipt: string | null | undefined;
  /** The date the note names; the ledger's own takes its place. */
  noted: string | null;
  /** Re-reads the detail after a saved edit; `settling` stays true until that read lands. */
  onSaved: () => void; settling: boolean;
}) {
  const { t, lang } = useLanguage();
  const modal = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  const [date, setDate] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice>(null);
  const head: PromiseStateHead | undefined = receipt ? detail.promiseStates?.[receipt] : undefined;
  useEffect(() => { if (open) modal.current?.showModal(); }, [open]);
  const due = head ? head.dueLocalDate : noted;
  const label = due ? dayLabel(due, lang) : t("meetingNoDue");
  const corrected = dueEditable(head) && due !== noted && <span className="meeting-due-corrected"
    title={noted ? t("meetingDueOriginal").replace("{date}", noted) : undefined}>{t("actionsUi.separator")}{t("meetingDueCorrected")}</span>;
  if (detail.meeting.phase !== "complete" || !api.editPromiseDue || !receipt || !dueEditable(head)) return <span title={due ?? undefined}>{label}{corrected}</span>;
  const close = () => { modal.current?.close(); };
  async function save(due: string | null) {
    if (!receipt || !head || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      await api.editPromiseDue!(detail.meeting.id, {
        receipt, due, expectedSeq: head.seq, editId: globalThis.crypto.randomUUID(),
      });
      onSaved();
      close();
    } catch (error) {
      setNotice({ key: failureCopy(error), error: true });
    } finally {
      setBusy(false);
    }
  }
  return <>
    <span>
      <button type="button" disabled={settling} aria-label={`${t("meetingDueEdit")}: ${label}`} title={[due, t("meetingDueEdit")].filter(Boolean).join("\n")}
        onClick={() => { setDate(head.dueLocalDate ?? ""); setNotice(null); setOpen(true); }}>{label}</button>
      {corrected}
    </span>
    {open && <dialog ref={modal} className="meeting-speaker-dialog" aria-label={t("meetingDueEditTitle")}
      onClose={() => setOpen(false)}
      onCancel={(event) => { if (busy) event.preventDefault(); }}>
      <form onSubmit={(event) => { event.preventDefault(); void save(date || null); }}>
        <h3>{t("meetingDueEditTitle")}</h3>
        <label>{t("todoDueLabel")}
          <input type="date" value={date} disabled={busy}
            onChange={(event) => setDate(event.currentTarget.value)} />
        </label>
        {noted && <p className="meeting-correction-hint">{t("meetingDueOriginal").replace("{date}", noted)}</p>}
        {notice?.error && <p role="alert">{t(notice.key)}</p>}
        <div className="meeting-speaker-dialog-actions">
          <button type="button" disabled={busy} onClick={() => void save(null)}>{t("meetingDueRemove")}</button>
          <button type="button" disabled={busy} onClick={close}>{t("cancel")}</button>
          <button type="submit" className="meeting-speaker-save" disabled={busy && !!date}>{t("meetingSpeakerSave")}</button>
        </div>
      </form>
    </dialog>}
  </>;
}
