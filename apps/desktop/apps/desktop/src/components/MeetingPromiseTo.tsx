import { useEffect, useRef, useState } from "react";
import type { Commitment, LocalDetail, LocalMeetings, PromiseSide } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import { dueEditable } from "./MeetingPromiseDue";

/** Who a to-do is owed to. While it is still owed, the name opens its correction. */
export function MeetingPromiseTo({ api, detail, promise, onSaved, settling }: {
  api: LocalMeetings; detail: LocalDetail; promise: Commitment;
  /** Re-reads the detail after a saved edit; `settling` stays true until that read lands. */
  onSaved: () => void; settling: boolean;
}) {
  const { t } = useLanguage();
  const modal = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  // The page reads itself again while the editor is open. Saving compares with what was shown then.
  const [expected, setExpected] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => { if (open) modal.current?.showModal(); }, [open]);
  const { receipt, to, unclearWhose, ownerConfirmed } = promise;
  const known = !to ? null : to.me ? t("me") : to.name;
  const label = known ? t("meetingTo").replace("{name}", known) : t("meetingToNobody");
  const editable = receipt && api.choosePromiseSide && detail.meeting.phase === "complete" && !unclearWhose
    && dueEditable(detail.promiseStates?.[receipt]);
  if (!editable) return known ? <span>{label}</span> : null;
  const named = (detail.meeting.participants ?? []).filter(p => p.name.trim() && p.name !== promise.who);
  const people = named.filter((p, i) => named.findIndex(q => q.name === p.name && q.email === p.email) === i);
  const shared = (name: string) => people.filter(p => p.name === name).length > 1;
  async function save(side: PromiseSide) {
    if (busy) return;
    setBusy(true);
    setFailed(false);
    try {
      const saved = await api.choosePromiseSide!(detail.meeting.id, {
        receipt: receipt!, editId: globalThis.crypto.randomUUID(), expected, ...side,
      });
      if (!saved) { setFailed(true); return; }
      onSaved();
      modal.current?.close();
    } catch { setFailed(true); }
    finally { setBusy(false); }
  }
  return <>
    <button type="button" disabled={settling} aria-label={`${t("meetingToEdit")}: ${label}`} title={t("meetingToEdit")}
      onClick={() => { setName(to && !to.me ? to.name : ""); setExpected(to?.id ?? null); setFailed(false); setOpen(true); }}>{label}</button>
    {open && <dialog ref={modal} className="dialog dialog-form" aria-label={t("meetingToEdit")} onClose={() => setOpen(false)}
      onCancel={event => { if (busy) event.preventDefault(); }}>
      <form onSubmit={event => { event.preventDefault(); if (name.trim()) void save({ to: "named", personName: name.trim() }); }}>
        <h3>{t("meetingToEdit")}</h3>
        <p>{promise.what}</p>
        {(people.length > 0 || !ownerConfirmed) && <div className="promise-to-people">
          {!ownerConfirmed && <button type="button" className="button" disabled={busy} onClick={() => void save({ to: "me" })}>{t("me")}</button>}
          {people.filter(p => p.personId || !shared(p.name)).map(({ name, email, personId }) => <button type="button" className="button" key={name + email} disabled={busy}
            onClick={() => void save(personId ? { to: "person", personId } : { to: "named", personName: name })}>
            {shared(name) && email ? `${name} (${email})` : name}</button>)}
        </div>}
        <label>{t("meetingSpeakerName")}
          <input value={name} maxLength={160} autoComplete="off" disabled={busy} onChange={event => setName(event.currentTarget.value)} />
        </label>
        {failed && <p role="alert">{t("ownershipFailed")}</p>}
        <div className="dialog-actions">
          {known && <button type="button" className="button danger" disabled={busy} onClick={() => void save({ to: "nobody" })}>{t("meetingToClear")}</button>}
          <button type="button" className="button" disabled={busy} onClick={() => modal.current?.close()}>{t("cancel")}</button>
          <button type="submit" className="button primary" disabled={busy || !name.trim()}>{t("meetingSpeakerSave")}</button>
        </div>
      </form>
    </dialog>}
  </>;
}
