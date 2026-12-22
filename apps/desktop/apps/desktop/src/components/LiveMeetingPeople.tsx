import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { LiveEvent, LocalMeetings } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import "../styles/live-meeting-people.css";

/** The calendar event the running recording belongs to; null until one is known. */
export function useLiveEvent(api: LocalMeetings["liveEvent"], id: string | null) {
  const [event, setEvent] = useState<LiveEvent | null>(null);
  const shown = useRef(id);
  useEffect(() => {
    let current = true;
    shown.current = id;
    setEvent(null);
    if (api && id) api.read(id).then(found => { if (current) setEvent(found); }, () => undefined);
    return () => { current = false; shown.current = null; };
  }, [api, id]);
  const rename = useCallback(async (email: string, name: string) => {
    await api?.name(email, name);
    setEvent(previous => previous && {
      ...previous, people: previous.people.map(person => person.email === email ? { ...person, name } : person),
    });
  }, [api]);
  const connect = useCallback(async () => {
    if (!api || !id) return;
    await api.grantAccess();
    const found = await api.read(id);
    if (shown.current === id) setEvent(found);
  }, [api, id]);
  return { event, rename, connect };
}

/** Who the calendar invited. An address without a name asks for one once; the answer is kept for later meetings. */
export function LiveMeetingPeople({ event, onRename, onConnect }: {
  event: LiveEvent | null;
  onConnect: () => Promise<void>;
  onRename: (email: string, name: string) => Promise<void>;
}) {
  const { t } = useLanguage();
  const known = useId();
  const [editing, setEditing] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const opener = useRef<HTMLButtonElement | null>(null);
  const field = useRef<HTMLInputElement | null>(null);
  // Everything here is disabled while a name is being saved, and what is disabled loses the focus.
  useEffect(() => {
    if (busy) return;
    if (editing) {
      if (failed) field.current?.focus();
      return;
    }
    opener.current?.focus();
    opener.current = null;
  }, [editing, busy, failed]);
  if (event?.needsAccess) return (
    <div className="live-people">
      <span className="live-people-label">{t("liveInvitedConnect")}</span>
      <button type="button" className="button" disabled={busy} onClick={() => {
        setBusy(true);
        setFailed(false);
        void onConnect().catch(() => setFailed(true)).finally(() => setBusy(false));
      }}>{t("calendarDraftGrant")}</button>
      {failed && <p role="alert">{t("calendarDraftUnavailable")}</p>}
    </div>
  );
  if (!event?.people.length) return null;
  const close = () => setEditing(null);
  async function save() {
    if (!editing || busy || !name.trim()) return;
    setBusy(true);
    setFailed(false);
    try {
      await onRename(editing, name.trim());
      close();
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="live-people" aria-label={t("liveInvited")}>
      <span className="live-people-label">{t("liveInvited")}</span>
      <ul>
        {event.people.map((person, index) => {
          const email = person.email;
          const label = person.name ?? email;
          return <li key={email ?? `${index}:${person.name}`}>
            {email
              ? <button type="button" className="live-person" data-unnamed={!person.name || undefined}
                  title={email} aria-expanded={editing === email}
                  aria-label={t(person.name ? "liveInvitedRename" : "liveInvitedName").replace("{person}", label ?? "")}
                  disabled={busy}
                  onClick={click => { opener.current = click.currentTarget; setName(person.name ?? ""); setFailed(false); setEditing(email); }}>
                  <span>{label}</span>{!person.name && <small>{t("liveInvitedWho")}</small>}
                </button>
              : <span className="live-person"><span>{label}</span></span>}
          </li>;
        })}
      </ul>
      {editing && <form onSubmit={submit => { submit.preventDefault(); void save(); }}
        onKeyDown={key => { if (key.key === "Escape" && !key.nativeEvent.isComposing && !busy) close(); }}>
        <label>{t("liveInvitedPrompt").replace("{email}", editing)}
          <input ref={field} autoFocus value={name} maxLength={254} autoComplete="off" list={known} disabled={busy}
            onChange={change => setName(change.currentTarget.value)} />
        </label>
        <datalist id={known}>{(event.known ?? []).map(person => <option key={person} value={person} />)}</datalist>
        <button type="submit" className="button" disabled={busy || !name.trim()}>{t("meetingSpeakerSave")}</button>
        <button type="button" className="button" disabled={busy} onClick={close}>{t("cancel")}</button>
        {failed && <p role="alert">{t("liveInvitedFailed")}</p>}
      </form>}
    </section>
  );
}
