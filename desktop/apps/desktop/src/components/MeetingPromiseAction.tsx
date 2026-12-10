import { useContext, useEffect, useState, type ReactNode } from "react";
import { isTerminal, type RunState } from "../data/harness";
import type { Commitment } from "../data/localMeetings";
import { canCalendar, canHandOff, MeetingHandoffContext, meetingPromiseKey } from "../data/meetingHandoff";
import { CALENDAR_RECEIPT_EVENT, calendarPromiseKey, draftFromPromise, readCalendarReceipt, type CalendarReceipt } from "../data/calendarEvents";
import { useLanguage } from "../strings/language";
import { runStateKey } from "./runs/labels";

export function MeetingPromiseAction({ promise, meetingId, index, title, summary, effectiveDue }: {
  promise: Commitment; meetingId: string; index: number; title: string; summary: string;
  /** The Brain ledger's due date; the note keeps the originally extracted one. */
  effectiveDue?: string | null;
}) {
  const handoff = useContext(MeetingHandoffContext);
  const { t } = useLanguage();
  const key = handoff && meetingPromiseKey(handoff.owner, meetingId, index, promise.receipt);
  const runId = key && localStorage.getItem(key);
  const [status, setStatus] = useState<{ id: string; state: RunState }>();
  const receiptKey = handoff && calendarPromiseKey(handoff.owner, meetingId, index, promise.receipt);
  // The promise's calendar link re-reads when a confirmed draft lands elsewhere too.
  const [calendarEvent, setCalendarEvent] = useState<CalendarReceipt | null>(() => readCalendarReceipt(receiptKey));
  useEffect(() => {
    const refresh = () => setCalendarEvent(readCalendarReceipt(receiptKey));
    refresh();
    window.addEventListener(CALENDAR_RECEIPT_EVENT, refresh);
    return () => window.removeEventListener(CALENDAR_RECEIPT_EVENT, refresh);
  }, [receiptKey]);
  const harness = handoff?.harness;
  useEffect(() => {
    if (!harness || !runId) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try {
        const run = await harness.getRun(runId);
        if (!active) return;
        setStatus({ id: run.runId, state: run.state });
        if (isTerminal(run.state)) return;
      } catch { /* Keep the link available while the harness reconnects. */ }
      if (active) timer = setTimeout(() => void refresh(), 5000);
    };
    void refresh();
    return () => { active = false; clearTimeout(timer); };
  }, [harness, runId]);

  if (!handoff || !key) return null;
  const currentDue = effectiveDue === undefined ? promise.due : effectiveDue;
  // The run link owns the promise once handed off; until then the draft offer stays.
  let runButton: ReactNode = null;
  if (runId) {
    const state = status?.id === runId ? t(runStateKey[status.state]) : t("meetingOpenRun");
    runButton = <button type="button" className="button meeting-promise-action"
      onClick={() => handoff.open({ kind: "run", runId })}>{state}</button>;
  } else if (canHandOff(promise, handoff.ownerName)) {
    function draft() {
      const short = summary.trim();
      return [promise.what, t("meetingRunDue") + " " + (currentDue ?? t("meetingNoDue")),
        t("meetingRunSource") + " " + title, short.length > 600 ? short.slice(0, 599) + "…" : short].join("\n");
    }
    runButton = <button type="button" className="button meeting-promise-action"
      onClick={() => handoff.open({ kind: "draft", text: draft(), promiseKey: key })}>{t("meetingArcaIt")}</button>;
  }
  // A calendar follow-up is the owner's own, whatever the work is; once an event
  // exists its reference stays with the promise, without completing it.
  const calendarUi = calendarEvent
    ? <small className="meeting-calendar-link">{t("meetingCalendarAdded")}</small>
    : handoff.openCalendar && canCalendar(promise, handoff.ownerName)
      ? <button type="button" className="button meeting-promise-action"
        onClick={() => handoff.openCalendar!({ draft: draftFromPromise({ ...promise, due: currentDue }), receiptKey: receiptKey ?? undefined })}>{t("meetingAddCalendar")}</button>
      : null;
  if (!runButton && !calendarUi) return null;
  return <span className="meeting-promise-actions">{runButton}{calendarUi}</span>;
}
