import { useEffect, useRef, useState } from "react";
import type { LocalDetail, LocalMeetings } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";

type Person = { name: string; personId: string | null; email?: string | null; source?: "calendar" | "transcript" | "legacy"; confirmed?: boolean };
type Notice = { key: StringKey; error?: boolean } | null;

// The daemon's roster messages are fixed; map them to the same friendly set as the other meeting tools.
function failureCopy(error: unknown): StringKey {
  const message = error && typeof error === "object" && "message" in error ? error.message : null;
  switch (message) {
    case "the roster changed; reopen the meeting and try again":
    case "the recording changed; try again with its latest notes": return "meetingActionsChanged";
    case "several participants share this name; include the email to say which one": return "meetingPeopleAmbiguous";
    default: return "meetingPeopleSaveFailed";
  }
}

function sourceLabel(person: Person, t: (key: StringKey) => string) {
  if (person.confirmed) return t("meetingPeopleConfirmed");
  if (person.source === "calendar") return t("meetingPeopleFromCalendar");
  if (person.source === "transcript") return t("meetingPeopleFromTranscript");
  return null;
}

/** The People section with per-person corrections, kept local to this meeting. */
export function MeetingPeople({ api, detail, onSaved, settling, people, onOpenPerson, open }: {
  api: LocalMeetings;
  detail: LocalDetail;
  /** Re-reads the detail after a saved edit; `settling` stays true until that read lands. */
  onSaved: () => void;
  settling: boolean;
  people: Person[];
  onOpenPerson?: (personId: string, meetingId: string) => void;
  open: (page: { kind: "people"; name: string }) => void;
}) {
  const { t } = useLanguage();
  const meeting = detail.meeting;
  const revision = detail.actionRevision;
  const [editing, setEditing] = useState<Person | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice>(null);
  const modal = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (editing) modal.current?.showModal(); }, [editing]);
  if (!people.length) return null;
  const editable = !!api.editParticipant && !!api.removeParticipant && !!meeting.participants && !!revision;
  const close = () => { modal.current?.close(); setEditing(null); };
  async function submit(remove: boolean) {
    if (!editing || !revision || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const from = { name: editing.name, email: editing.email };
      if (remove) {
        await api.removeParticipant!(meeting.id, { revision, from });
      } else {
        await api.editParticipant!(meeting.id, { revision, from, to: { name: name.trim(), email: email.trim() } });
      }
      onSaved();
      close();
    } catch (error) {
      setNotice({ key: failureCopy(error), error: true });
    } finally {
      setBusy(false);
    }
  }
  return <section className="meeting-links" data-testid="meeting-people">
    <strong>{t("memoryPeople")}</strong>
    <ul className="meeting-people">
      {people.map((person, index) => {
        const label = sourceLabel(person, t);
        // Two people with one name are told apart by their email, or else by where they came from.
        const twin = people.some((other) => other !== person && other.name === person.name);
        const detail = twin ? person.email || label : null;
        const who = detail ? `${person.name} (${detail})` : person.name;
        return <li className="meeting-person" key={person.personId ?? `${index}:${person.name}:${person.email ?? ""}`}>
          <button type="button" className="meeting-citation"
            onClick={() => person.personId && onOpenPerson ? onOpenPerson(person.personId, meeting.id) : open({ kind: "people", name: person.name })}>
            {person.name}
          </button>
          {twin && person.email && <small className="meeting-person-email">{person.email}</small>}
          {editable && <button type="button" className="meeting-person-edit" aria-haspopup="dialog" disabled={settling}
            aria-label={t("meetingPeopleEdit").replace("{name}", who)}
            title={[t("meetingPeopleEdit").replace("{name}", who), label].filter(Boolean).join("\n")}
            onClick={() => { setName(person.name); setEmail(person.email ?? ""); setNotice(null); setEditing(person); }}>
            <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
              <path d="M12 20h9" /><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
            </svg>
          </button>}
          {label && (person.confirmed || twin) && <small data-confirmed={person.confirmed || undefined}>{label}</small>}
        </li>;
      })}
    </ul>
    {notice && !editing && <p className="meeting-actions-status" role={notice.error ? "alert" : "status"}>{t(notice.key)}</p>}
    {editing && <dialog ref={modal} className="dialog dialog-form" aria-label={t("meetingPeopleEditTitle")}
      onClose={() => setEditing(null)}
      onCancel={(event) => { if (busy) event.preventDefault(); }}>
      <form onSubmit={(event) => { event.preventDefault(); void submit(false); }}>
        <h3>{t("meetingPeopleEditTitle")}</h3>
        <label>{t("meetingPeopleName")}
          <input value={name} maxLength={254} autoComplete="off" disabled={busy}
            onChange={(event) => setName(event.currentTarget.value)} />
        </label>
        <label>{t("meetingPeopleEmail")}
          <input type="email" value={email} maxLength={254} autoComplete="off" disabled={busy}
            onChange={(event) => setEmail(event.currentTarget.value)} />
        </label>
        {notice?.error && <p role="alert">{t(notice.key)}</p>}
        <div className="dialog-actions">
          <button type="button" className="button danger" disabled={busy} onClick={() => void submit(true)}>{t("meetingPeopleRemove")}</button>
          <button type="button" className="button" disabled={busy} onClick={close}>{t("cancel")}</button>
          <button type="submit" className="button primary"
            disabled={busy || (!name.trim() && !email.trim())}>{t("meetingSpeakerSave")}</button>
        </div>
      </form>
    </dialog>}
  </section>;
}
