import { useCallback, useEffect, useRef, useState } from "react";
import { draftProblem, draftReview, writeCalendarReceipt, type CalendarAuthorization, type CalendarDraft, type CalendarEventApi, type CalendarListEntry, type CalendarWriteOutcome, type CalendarWriteRequest } from "../data/calendarEvents";
import { asErrorBody } from "../data/harness";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/calendar-draft.css";

// The one reviewed write: the destination calendar, title, date, time or
// all-day, and time zone are all shown. Confirm is the only writer, cancel
// writes nothing, and the confirmed request keeps one idempotency key until its
// outcome is known: the fields lock, a retry only rechecks, and a promise's
// form reads the waiting request back from the daemon when it opens again.
// Only the person releases an unconfirmed request, after the daemon rechecked
// it once more. Without Full Calendar Access the form offers the one explicit
// ask (or the way to System Settings); read access is never treated as
// consent to write.

const FOCUSABLE = "button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])";

type DraftProps = {
  api: CalendarEventApi;
  /** Fields known before the form opened; the rest start empty and block the confirm. */
  initial: CalendarDraft;
  /** When set, the confirmed outcome is kept with the promise it came from. */
  receiptKey?: string;
  onWritten?: (outcome: CalendarWriteOutcome) => void;
  onClose: () => void;
};

/** One form per request: another promise's request opens its own draft and receipt. */
export function CalendarEventDraft(props: DraftProps) {
  return <DraftForm key={props.receiptKey ?? ""} {...props} />;
}

function DraftForm({ api, initial, receiptKey, onClose, onWritten }: DraftProps) {
  const { lang, t } = useLanguage();
  const [draft, setDraft] = useState(initial);
  const [calendars, setCalendars] = useState<CalendarListEntry[] | null>(null);
  const [authorization, setAuthorization] = useState<CalendarAuthorization | null>(null);
  const [loadCode, setLoadCode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [unconfirmed, setUnconfirmed] = useState(false);
  const [released, setReleased] = useState(false);
  const [granting, setGranting] = useState(false);
  const [result, setResult] = useState<CalendarWriteOutcome | null>(null);
  const [busy, setBusy] = useState(false);
  // The request already sent whose outcome is not known yet: replayed as is,
  // so a retry rechecks the same key and the same draft.
  const [sent, setSent] = useState<CalendarWriteRequest | null>(null);
  // A promise's form waits for what the daemon already holds for it.
  const [claimRead, setClaimRead] = useState(!receiptKey);
  const panel = useRef<HTMLDivElement>(null);
  const dismiss = useRef<(() => void) | null>(null);
  dismiss.current = busy ? null : onClose;
  const problem = draftProblem(draft);
  const calendarTitle = calendars?.find((entry) => entry.id === draft.calendarId)?.title ?? null;

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape" && !event.defaultPrevented && dismiss.current) {
        event.preventDefault();
        dismiss.current();
      } else if (event.key === "Tab" && panel.current) {
        keepFocusIn(panel.current, event);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("keydown", onKey); previous?.focus?.(); };
  }, []);

  const loadCalendars = useCallback(() => {
    let active = true;
    setLoadCode(null);
    api.calendars().then((list) => {
      if (!active) return;
      setAuthorization(list.authorization);
      setCalendars(list.calendars);
      // One writable calendar is the only choice; with more, the person picks.
      setDraft((current) => current.calendarId && list.calendars.some((entry) => entry.id === current.calendarId)
        ? current
        : { ...current, calendarId: list.calendars.length === 1 ? list.calendars[0]!.id : null });
    }, (cause) => {
      if (active) setLoadCode(asErrorBody(cause).code);
    });
    return () => { active = false; };
  }, [api]);
  useEffect(() => loadCalendars(), [loadCalendars]);

  useEffect(() => {
    if (!receiptKey) return;
    let active = true;
    api.claim(receiptKey).then((claim) => {
      if (!active) return;
      if (claim.status === "pending") {
        const request = claim.request;
        setSent(request);
        setDraft({ calendarId: request.calendarId, title: request.title, date: request.date, startTime: request.startTime,
          endTime: request.endTime, allDay: request.allDay, timeZone: request.timeZone });
        setUnconfirmed(true);
      } else if (claim.status === "created" && claim.eventId) {
        // The event was saved, but its reply never reached a form.
        writeCalendarReceipt(receiptKey, { eventId: claim.eventId, calendarId: claim.calendarId });
        setDraft((current) => ({ ...current, calendarId: claim.calendarId }));
        setResult({ status: "duplicate", eventId: claim.eventId, calendarId: claim.calendarId });
      }
      setClaimRead(true);
    }, (cause) => {
      if (active) setLoadCode(asErrorBody(cause).code);
    });
    return () => { active = false; };
  }, [api, receiptKey]);

  function settled(outcome: CalendarWriteOutcome) {
    setSent(null);
    if (receiptKey && outcome.eventId) {
      writeCalendarReceipt(receiptKey, { eventId: outcome.eventId, calendarId: outcome.calendarId });
    }
    onWritten?.(outcome);
    setResult(outcome);
  }

  async function confirm() {
    if (!sent && (problem || !draft.calendarId)) return;
    const request: CalendarWriteRequest = sent ?? {
      idempotencyKey: crypto.randomUUID(), subject: receiptKey ?? null, calendarId: draft.calendarId!, title: draft.title.trim(),
      date: draft.date, startTime: draft.allDay ? null : draft.startTime,
      endTime: draft.allDay ? null : draft.endTime, allDay: draft.allDay, timeZone: draft.timeZone,
    };
    setSent(request);
    setBusy(true);
    setError(null);
    setReleased(false);
    try {
      const outcome = await api.create(request);
      // Still unknown: nothing was written again, and the request stays for
      // the next read-only recheck.
      setUnconfirmed(outcome.status === "unconfirmed");
      if (outcome.status !== "unconfirmed") settled(outcome);
    } catch (cause) {
      const code = asErrorBody(cause).code;
      setError(code);
      // A fresh request refused before any write can change again; a replay
      // stays locked, because its first attempt may have saved the event.
      if (NO_WRITE.has(code) && !sent) {
        setSent(null);
        setUnconfirmed(false);
      }
      if (code === "calendarMissing" && !sent) {
        setDraft((current) => ({ ...current, calendarId: null }));
        loadCalendars();
      }
    } finally {
      setBusy(false);
    }
  }

  async function release() {
    if (!sent) return;
    setBusy(true);
    setError(null);
    try {
      const outcome = await api.release(sent);
      setUnconfirmed(false);
      if (outcome.status === "released") {
        setSent(null);
        setReleased(true);
      } else {
        settled(outcome);
      }
    } catch (cause) {
      setError(asErrorBody(cause).code);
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

  const locked = Boolean(sent) || busy;
  const ready = authorization === "fullAccess" && claimRead;

  return (
    <div className="calendar-draft-scrim" onPointerDown={(event) => { if (event.target === event.currentTarget && !busy) onClose(); }}>
      <div ref={panel} className="calendar-draft" role="dialog" aria-modal="true" aria-label={t("calendarDraftTitle")} tabIndex={-1}>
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
              : calendars && claimRead ? (
                <div className="calendar-draft-fields">
                  <label>{t("calendarDraftCalendar")}
                    <select value={draft.calendarId ?? ""} disabled={locked} onChange={(event) => set({ calendarId: event.target.value || null })}>
                      {!draft.calendarId && <option value="" disabled>{t("choose")}</option>}
                      {calendars.map((entry) => <option key={entry.id} value={entry.id}>{entry.title}</option>)}
                    </select>
                  </label>
                  <label>{t("calendarDraftEventTitle")}
                    <input type="text" value={draft.title} maxLength={200} disabled={locked} onChange={(event) => set({ title: event.target.value })} />
                  </label>
                  <div className="calendar-draft-row">
                    <label>{t("calendarDraftDate")}
                      <input type="date" value={draft.date} disabled={locked} onChange={(event) => set({ date: event.target.value })} />
                    </label>
                    <label className="calendar-draft-allday">
                      <input type="checkbox" checked={draft.allDay} disabled={locked} onChange={(event) => set({ allDay: event.target.checked })} />
                      {t("calendarDraftAllDay")}
                    </label>
                  </div>
                  {!draft.allDay && (
                    <div className="calendar-draft-row">
                      <label>{t("calendarDraftStart")}
                        <input type="time" value={draft.startTime ?? ""} disabled={locked} onChange={(event) => set({ startTime: event.target.value || null })} />
                      </label>
                      <label>{t("calendarDraftEnd")}
                        <input type="time" value={draft.endTime ?? ""} disabled={locked} onChange={(event) => set({ endTime: event.target.value || null })} />
                      </label>
                    </div>
                  )}
                  <label>{t("calendarDraftTimeZone")}
                    <select value={draft.timeZone} disabled={locked} onChange={(event) => set({ timeZone: event.target.value })}>
                      {timeZones(draft.timeZone).map((zone) => <option key={zone} value={zone}>{zone}</option>)}
                    </select>
                  </label>
                </div>
              ) : <p role="status">{t("calendarDraftUnavailable")}</p>}
            {ready && (
              <p className="calendar-draft-review" data-testid="calendar-review">
                <strong>{t("calendarDraftReview")}</strong>
                {draftReview(draft, calendarTitle, lang)}
              </p>
            )}
            {error && <p role="alert">{errorLine(error)}</p>}
            {unconfirmed && <p role="alert">{t("calendarDraftUnconfirmed")}</p>}
            {released && <p role="status">{t("calendarDraftReleased")}</p>}
            {problem && !sent && ready && (
              <p className="calendar-draft-incomplete">
                {problem === "order" ? t("calendarDraftTimeOrder") : t("calendarDraftIncomplete")}
              </p>
            )}
            {ready && (
              <div className="calendar-draft-actions">
                <button type="button" className="button" onClick={onClose} disabled={busy}>{t("cancel")}</button>
                {sent && unconfirmed && (
                  <button type="button" className="button" disabled={busy} onClick={() => void release()}>{t("calendarDraftRelease")}</button>
                )}
                <button type="button" className="button primary" disabled={(!sent && Boolean(problem)) || busy} onClick={() => void confirm()}>
                  {sent && !busy ? t("calendarDraftRecheck") : t("calendarDraftConfirm")}
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** Refusals the daemon answers before any write is attempted. */
const NO_WRITE = new Set(["calendarNeedsAccess", "calendarMissing", "calendarAmbiguousTime", "badRequest"]);

/** Tab and Shift-Tab cycle inside the open form instead of reaching the page behind it. */
function keepFocusIn(panel: HTMLElement, event: KeyboardEvent) {
  const items = [...panel.querySelectorAll<HTMLElement>(FOCUSABLE)];
  if (items.length === 0) { event.preventDefault(); panel.focus(); return; }
  const first = items[0]!, last = items[items.length - 1]!;
  const inside = panel.contains(document.activeElement);
  if (event.shiftKey ? !inside || document.activeElement === first || document.activeElement === panel : !inside || document.activeElement === last) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
  }
}

/** The zones the form offers: the current one first, then the standard IANA list. */
function timeZones(current: string): string[] {
  const supported = typeof Intl !== "undefined" && "supportedValuesOf" in Intl
    ? (Intl as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf?.("timeZone") ?? []
    : [];
  return [current, ...supported.filter((zone) => zone !== current)];
}
