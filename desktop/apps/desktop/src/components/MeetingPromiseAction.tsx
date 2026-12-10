import { useContext, useEffect, useState } from "react";
import { isTerminal, type RunState } from "../data/harness";
import type { Commitment } from "../data/localMeetings";
import { canHandOff, MeetingHandoffContext, meetingPromiseKey } from "../data/meetingHandoff";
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
  if (runId) {
    const state = status?.id === runId ? t(runStateKey[status.state]) : t("meetingOpenRun");
    return <button type="button" className="button meeting-promise-action"
      onClick={() => handoff.open({ kind: "run", runId })}>{state}</button>;
  }
  if (!canHandOff(promise, handoff.ownerName)) return null;
  function draft() {
    const short = summary.trim();
    // The next draft runs against the corrected deadline, not the note's original extraction.
    return [promise.what, t("meetingRunDue") + " " + (effectiveDue ?? promise.due ?? t("meetingNoDue")),
      t("meetingRunSource") + " " + title, short.length > 600 ? short.slice(0, 599) + "…" : short].join("\n");
  }
  return <button type="button" className="button meeting-promise-action"
    onClick={() => handoff.open({ kind: "draft", text: draft(), promiseKey: key })}>{t("meetingArcaIt")}</button>;
}
