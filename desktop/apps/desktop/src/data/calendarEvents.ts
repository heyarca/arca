// One reviewed calendar event: the shell lists the writable calendars, the
// person fills or fixes every field, and only the confirmed draft is written -
// once, per idempotency key. A lost reply is rechecked read-only for the
// event the first write saved (adopted/duplicate) or reported unconfirmed, so
// a retry never silently creates a second event. Full Calendar Access is
// granted only through the form's own ask; read access is never treated as
// consent to write. The promise receipt lives in localStorage like the
// meeting run link, without marking the promise complete.

import type { Commitment } from "./localMeetings";

export type CalendarListEntry = { id: string; title: string };

/** The Mac's Calendar access state; only `fullAccess` lists calendars or writes. */
export type CalendarAuthorization = "fullAccess" | "writeOnly" | "denied" | "restricted" | "notDetermined";

export type CalendarList = { authorization: CalendarAuthorization; calendars: CalendarListEntry[] };

/** What the review form holds. Missing fields stay null/empty and block the confirm. */
export type CalendarDraft = {
  calendarId: string | null;
  title: string;
  /** Local date `YYYY-MM-DD`; start/end are wall-clock `HH:MM` in `timeZone`. */
  date: string;
  startTime: string | null;
  endTime: string | null;
  allDay: boolean;
  timeZone: string;
};

export type CalendarWriteRequest = {
  idempotencyKey: string;
  /** The promise the event is for; the daemon never writes it twice under a new key. */
  subject: string | null;
  calendarId: string;
  title: string;
  date: string;
  startTime: string | null;
  endTime: string | null;
  allDay: boolean;
  timeZone: string;
};

export type CalendarWriteOutcome = {
  /** "created" after a fresh save; "adopted"/"duplicate" when the retry found the first one;
   *  "unconfirmed" when the outcome is still unknown and nothing more is written;
   *  "released" when the person found no event and the draft may be confirmed again. */
  status: "created" | "adopted" | "duplicate" | "unconfirmed" | "released";
  eventId: string | null;
  calendarId: string;
};

/** What a promise already holds in the daemon: a confirmed draft still waiting on its
 *  outcome (shown again under its own key), or the event a lost reply already saved. */
export type CalendarClaim =
  | { status: "none" }
  | { status: "pending"; request: CalendarWriteRequest }
  | { status: "created"; eventId: string | null; calendarId: string };

/** What opens the review form: the known fields and, for a promise, the receipt key to keep. */
export type CalendarDraftRequest = { draft: CalendarDraft; receiptKey?: string };

export interface CalendarEventApi {
  calendars(): Promise<CalendarList>;
  /** The one explicit ask for Full Calendar Access; only ever started from the form. */
  grantAccess(): Promise<{ authorization: CalendarAuthorization }>;
  create(request: CalendarWriteRequest): Promise<CalendarWriteOutcome>;
  claim(subject: string): Promise<CalendarClaim>;
  /** After one more read-only recheck, drops an unconfirmed draft the person did not find. */
  release(request: CalendarWriteRequest): Promise<CalendarWriteOutcome>;
}

/** A draft opens with only the known fields; nothing else is guessed. */
export function emptyDraft(): CalendarDraft {
  return { calendarId: null, title: "", date: "", startTime: null, endTime: null, allDay: false, timeZone: localTimeZone() };
}

/** A meeting follow-up prefills only what the promise already says: the what and the due date. */
export function draftFromPromise(promise: Commitment): CalendarDraft {
  const due = promise.due?.trim() ?? "";
  return { ...emptyDraft(), title: promise.what.trim(), date: isDate(due) ? due : "" };
}

export function localTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
export const isDate = (value: string) => {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const [year, month, day] = value.split("-").map(Number);
  const date = new Date(Date.UTC(year!, month! - 1, day!));
  return date.getUTCFullYear() === year && date.getUTCMonth() === month! - 1 && date.getUTCDate() === day;
};

/** Null when the draft is complete; otherwise the field that still needs a choice. */
export function draftProblem(draft: CalendarDraft): "calendar" | "title" | "date" | "times" | "order" | null {
  if (!draft.calendarId) return "calendar";
  if (!draft.title.trim()) return "title";
  if (!isDate(draft.date)) return "date";
  if (draft.allDay) return null;
  if (!TIME.test(draft.startTime ?? "") || !TIME.test(draft.endTime ?? "")) return "times";
  if (draft.endTime! <= draft.startTime!) return "order";
  return null;
}

/** The exact wall-clock line the write will use, shown above the confirm. */
export function draftReview(draft: CalendarDraft, calendarTitle: string | null, lang: "ko" | "en"): string {
  const date = isDate(draft.date)
    ? new Intl.DateTimeFormat(lang === "ko" ? "ko-KR" : "en-US", { dateStyle: "long", timeZone: "UTC" })
      .format(new Date(draft.date + "T00:00:00Z"))
    : "";
  const time = draft.allDay || !TIME.test(draft.startTime ?? "") || !TIME.test(draft.endTime ?? "")
    ? ""
    : ` ${draft.startTime}\u2013${draft.endTime}`;
  return [calendarTitle, draft.title.trim(), date + time, draft.timeZone].filter(Boolean).join(" · ");
}

export const CALENDAR_RECEIPT_EVENT = "arca:calendar-receipt";

/** The promise's calendar link, keyed like the worker run link by owner, meeting and receipt. */
export function calendarPromiseKey(owner: string, id: string, index: number, receipt?: string | null) {
  return "arca:meeting-calendar:" + JSON.stringify([owner, id, receipt || index]);
}

/** Where the promise's event went; no user text, just the provider reference. */
export type CalendarReceipt = { eventId: string; calendarId: string };

export function readCalendarReceipt(key: string | null): CalendarReceipt | null {
  if (!key) return null;
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    return value && typeof value.eventId === "string" && typeof value.calendarId === "string" ? value : null;
  } catch {
    return null;
  }
}

export function writeCalendarReceipt(key: string, receipt: CalendarReceipt) {
  try {
    localStorage.setItem(key, JSON.stringify(receipt));
    window.dispatchEvent(new Event(CALENDAR_RECEIPT_EVENT));
  } catch { /* not remembered; the form result still shows the event */ }
}
