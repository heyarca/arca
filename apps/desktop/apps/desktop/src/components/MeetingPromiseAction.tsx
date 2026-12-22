import { useContext, useEffect, useState } from "react";
import type { Commitment } from "../data/localMeetings";
import { canCalendar, canHandOff, MeetingHandoffContext } from "../data/meetingHandoff";
import { CALENDAR_RECEIPT_EVENT, calendarPromiseKey, draftFromPromise, readCalendarReceipt, type CalendarReceipt } from "../data/calendarEvents";
import { useLanguage } from "../strings/language";

export function MeetingPromiseAction({ promise, meetingId, index, title, summary, effectiveDue }: {
  promise: Commitment; meetingId: string; index: number; title: string; summary: string;
  /** The Brain ledger's due date; the note keeps the originally extracted one. */
  effectiveDue?: string | null;
}) {
  const handoff = useContext(MeetingHandoffContext);
  const { t } = useLanguage();
  const receiptKey = handoff && calendarPromiseKey(handoff.owner, meetingId, index, promise.receipt);
  // The promise's calendar link re-reads when a confirmed draft lands elsewhere too.
  const [calendarEvent, setCalendarEvent] = useState<CalendarReceipt | null>(() => readCalendarReceipt(receiptKey));
  useEffect(() => {
    const refresh = () => setCalendarEvent(readCalendarReceipt(receiptKey));
    refresh();
    window.addEventListener(CALENDAR_RECEIPT_EVENT, refresh);
    return () => window.removeEventListener(CALENDAR_RECEIPT_EVENT, refresh);
  }, [receiptKey]);

  if (!handoff) return null;
  const currentDue = effectiveDue === undefined ? promise.due : effectiveDue;
  function draft() {
    const short = summary.trim();
    return [promise.what, `${t("meetingTaskDue")} ${currentDue ?? t("meetingNoDue")}`, `${t("meetingTaskSource")} ${title}`,
      short.length > 600 ? short.slice(0, 599) + "…" : short].join("\n");
  }
  const arcaIt = canHandOff(promise, handoff.ownerName) && <button type="button" className="button meeting-promise-action"
    onClick={() => handoff.draft(draft())}>{t("meetingArcaIt")}</button>;
  // A calendar follow-up is the owner's own, whatever the work is; once an event
  // exists its reference stays with the promise, without completing it.
  const calendarUi = calendarEvent
    ? <small className="meeting-calendar-link">{t("meetingCalendarAdded")}</small>
    : handoff.openCalendar && canCalendar(promise, handoff.ownerName)
      ? <button type="button" className="button meeting-promise-action"
        onClick={() => handoff.openCalendar!({ draft: draftFromPromise({ ...promise, due: currentDue }), receiptKey: receiptKey ?? undefined })}>{t("meetingAddCalendar")}</button>
      : null;
  if (!arcaIt && !calendarUi) return null;
  return <span className="meeting-promise-actions">{arcaIt}{calendarUi}</span>;
}
