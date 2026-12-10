import { useCallback, useEffect, useRef, useState } from "react";
import { draftProblem, draftReview, writeCalendarReceipt, type CalendarAuthorization, type CalendarDraft, type CalendarEventApi, type CalendarListEntry, type CalendarWriteOutcome } from "../data/calendarEvents";
import { asErrorBody } from "../data/harness";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/calendar-draft.css";

// The one reviewed write: the destination calendar, title, date, time or
// all-day, and time zone are all shown. Confirm is the only writer, cancel
// writes nothing, and one idempotency key rides with the confirmed draft, so
// a retry after a lost reply either adopts the saved event or reports it
// unconfirmed - never a second save. Without Full Calendar Access the form
// offers the one explicit ask (or the way to System Settings); read access is
// never treated as consent to write.

export function CalendarEventDraft({ api, initial, receiptKey, onClose, onWritten }: {
  api: CalendarEventApi;
  /** Fields known before the form opened; the rest start empty and block the confirm. */
  initial: CalendarDraft;
  /** When set, the confirmed outcome is kept with the promise it came from. */
  receiptKey?: string;
  onWritten?: (outcome: CalendarWriteOutcome) => void;
  onClose: () => void;
}) {
  const { lang, t } = useLanguage();
  const [draft, setDraft] = useState(initial);
  const [calendars, setCalendars] = useState<CalendarListEntry[] | null>(null);
  const [authorization, setAuthorization] = useState<CalendarAuthorization | null>(null);
  const [loadCode, setLoadCode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [unconfirmed, setUnconfirmed] = useState(false);
  const [granting, setGranting] = useState(false);
  const [result, setResult] = useState<CalendarWriteOutcome | null>(null);
  const [busy, setBusy] = useState(false);
  // One key per confirmed draft: a retry after a lost reply replays it, and
  // the daemon answers with the event it already saved or reports unconfirmed.
  const key = useRef<string | null>(null);
  const problem = draftProblem(draft);
  const calendarTitle = calendars?.find((entry) => entry.id === draft.calendarId)?.title ?? null;

  const loadCalendars = useCallback(() => {
    let active = true;
    setLoadCode(null);
    api.calendars().then((list) => {
      if (!active) return;
      setAuthorization(list.authorization);
      setCalendars(list.calendars);
      setDraft((current) => current.calendarId && list.calendars.some((entry) => entry.id === current.calendarId)
        ? current
        : { ...current, calendarId: list.calendars[0]?.id ?? null });
    }, (cause) => {
      if (active) setLoadCode(asErrorBody(cause).code);
    });
    return () => { active = false; };
  }, [api]);
  useEffect(() => loadCalendars(), [loadCalendars]);

  async function confirm() {
    if (problem || !draft.calendarId) return;
    key.current ??= crypto.randomUUID();
    setBusy(true);
    setError(null);
    setUnconfirmed(false);
    try {
      const outcome = await api.create({
        idempotencyKey: key.current, calendarId: draft.calendarId, title: draft.title.trim(),
        date: draft.date, startTime: draft.allDay ? null : draft.startTime,
        endTime: draft.allDay ? null : draft.endTime, allDay: draft.allDay, timeZone: draft.timeZone,
      });
      if (outcome.status === "unconfirmed") {
        // Still unknown: nothing was written again, and the key stays for the
        // next read-only recheck.
        setUnconfirmed(true);
        return;
      }
      key.current = null;
      if (receiptKey && outcome.eventId) {
        writeCalendarReceipt(receiptKey, { eventId: outcome.eventId, calendarId: outcome.calendarId });
      }
      onWritten?.(outcome);
      setResult(outcome);
    } catch (cause) {
      const code = asErrorBody(cause).code;
      setError(code);
      if (code === "calendarMissing") {
        setDraft((current) => ({ ...current, calendarId: null }));
        loadCalendars();
      }
    } finally {
      setBusy(false);
    }
  }

  async function grant() {
    setGranting(true);
    try {
      const { authorization } = await api.grantAccess();
      setAuthorization(authorization);
      if (authorization === "fullAccess") loadCalendars();
    } catch (cause) {
      setError(asErrorBody(cause).code);
    } finally {
      setGranting(false);
    }
  }

  const set = (change: Partial<CalendarDraft>) => setDraft((current) => ({ ...current, ...change }));
  const errorLine = (code: string) => code === "calendarNeedsAccess" ? t("calendarDraftNeedsAccess")
    : code === "calendarMissing" ? t("calendarDraftMissingCalendar")
    : code === "calendarAmbiguousTime" ? t("calendarDraftAmbiguousTime")
    : code === "calendarUnsupported" ? t("calendarDraftUnsupported")
    : code === "calendarDraftConflict" ? t("calendarDraftConflict")
    : t("calendarDraftUnavailable");

  return (
    <div className="calendar-draft-scrim" onPointerDown={(event) => { if (event.target === event.currentTarget && !busy) onClose(); }}>
      <div className="calendar-draft" role="dialog" aria-modal="true" aria-label={t("calendarDraftTitle")} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape" && !event.defaultPrevented && !busy) { event.preventDefault(); onClose(); } }}>
        <button type="button" className="icon-button calendar-draft-close" onClick={onClose} disabled={busy} aria-label={t("closeSheet")} title={t("closeSheet")}><Icon name="close" /></button>
        <h2>{t("calendarDraftTitle")}</h2>
        {result ? (
          <div className="calendar-draft-result" role="status">
            <p>{result.status === "duplicate"
              ? t("calendarDraftDuplicate").replace("{calendar}", calendarTitle ?? "")
              : t("calendarDraftCreated").replace("{calendar}", calendarTitle ?? "")}</p>
            <button type="button" className="button" onClick={onClose}>{t("closeSheet")}</button>
          </div>
        ) : (
          <>
            {loadCode ? <p role="alert">{errorLine(loadCode)}</p>
              : authorization && authorization !== "fullAccess" ? (
                <div className="calendar-draft-access">
                  <p>{authorization === "denied" || authorization === "restricted"
                    ? t("calendarDraftNeedsAccess")
                    : t("calendarDraftAskAccess")}</p>
                  {(authorization === "notDetermined" || authorization === "writeOnly") && (
                    <button type="button" className="button primary" disabled={granting} onClick={() => void grant()}>
                      {granting ? t("calendarDraftGranting") : t("calendarDraftGrant")}
                    </button>
                  )}
                </div>
              )
              : calendars ? (
                <div className="calendar-draft-fields">
                  <label>{t("calendarDraftCalendar")}
                    <select value={draft.calendarId ?? ""} onChange={(event) => set({ calendarId: event.target.value || null })}>
                      {calendars.map((entry) => <option key={entry.id} value={entry.id}>{entry.title}</option>)}
                    </select>
                  </label>
                  <label>{t("calendarDraftEventTitle")}
                    <input type="text" value={draft.title} maxLength={200} onChange={(event) => set({ title: event.target.value })} />
                  </label>
                  <div className="calendar-draft-row">
                    <label>{t("calendarDraftDate")}
                      <input type="date" value={draft.date} onChange={(event) => set({ date: event.target.value })} />
                    </label>
                    <label className="calendar-draft-allday">
                      <input type="checkbox" checked={draft.allDay} onChange={(event) => set({ allDay: event.target.checked })} />
                      {t("calendarDraftAllDay")}
                    </label>
                  </div>
                  {!draft.allDay && (
                    <div className="calendar-draft-row">
                      <label>{t("calendarDraftStart")}
                        <input type="time" value={draft.startTime ?? ""} onChange={(event) => set({ startTime: event.target.value || null })} />
                      </label>
                      <label>{t("calendarDraftEnd")}
                        <input type="time" value={draft.endTime ?? ""} onChange={(event) => set({ endTime: event.target.value || null })} />
                      </label>
                    </div>
                  )}
                  <label>{t("calendarDraftTimeZone")}
                    <select value={draft.timeZone} onChange={(event) => set({ timeZone: event.target.value })}>
                      {timeZones(draft.timeZone).map((zone) => <option key={zone} value={zone}>{zone}</option>)}
                    </select>
                  </label>
                </div>
              ) : <p role="status">{t("calendarDraftUnavailable")}</p>}
            {authorization === "fullAccess" && (
              <p className="calendar-draft-review" data-testid="calendar-review">
                <strong>{t("calendarDraftReview")}</strong>
                {draftReview(draft, calendarTitle, lang)}
              </p>
            )}
            {error && <p role="alert">{errorLine(error)}</p>}
            {unconfirmed && <p role="alert">{t("calendarDraftUnconfirmed")}</p>}
            {problem && authorization === "fullAccess" && (
              <p className="calendar-draft-incomplete">
                {problem === "order" ? t("calendarDraftTimeOrder") : t("calendarDraftIncomplete")}
              </p>
            )}
            {authorization === "fullAccess" && (
              <div className="calendar-draft-actions">
                <button type="button" className="button" onClick={onClose} disabled={busy}>{t("cancel")}</button>
                <button type="button" className="button primary" disabled={Boolean(problem) || busy} onClick={() => void confirm()}>
                  {t("calendarDraftConfirm")}
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** The zones the form offers: the current one first, then the standard IANA list. */
function timeZones(current: string): string[] {
  const supported = typeof Intl !== "undefined" && "supportedValuesOf" in Intl
    ? (Intl as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf?.("timeZone") ?? []
    : [];
  return [current, ...supported.filter((zone) => zone !== current)];
}
