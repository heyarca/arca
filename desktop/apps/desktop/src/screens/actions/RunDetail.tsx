import { useEffect, useMemo, useRef, useState } from "react";
import { Composer } from "../../components/Composer";
import { Icon } from "../../components/Icon";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { applyRunEvents, asErrorBody, isTerminal, mergeEvents, newIdempotencyKey, newerSummary } from "../../data/harness";
import type {
  ApprovalDecision, ApprovalState, ApprovalSummary, DiffFile, ErrorBody, EventsPage, HarnessData,
  LiveRun, RunEvent, StepStatus, WorkflowStep,
} from "../../data/harness";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { ApprovalCard } from "../../components/runs/ApprovalCard";
import { DiffViewer } from "../../components/runs/DiffViewer";
import { RunTimeline } from "../../components/runs/RunTimeline";
import { WorkflowGraph } from "../../components/runs/WorkflowGraph";
import { errorKey, runStateKey } from "../../components/runs/labels";

type Desktop = Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;

export function RunDetail({ data, desktop, runId, onBack }: {
  data: HarnessData; desktop: Desktop; runId: string; onBack: () => void;
}) {
  const { t } = useLanguage();
  const [run, setRun] = useState<LiveRun | null>(null);
  const [events, setEvents] = useState<RunEvent[]>([]);
  const [error, setError] = useState<ErrorBody | null>(null);
  const [notice, setNotice] = useState<StringKey | null>(null);
  const [approvalNotice, setApprovalNotice] = useState<StringKey | null>(null);
  const [approvalOverride, setApprovalOverride] = useState<ApprovalSummary | null>(null);
  const [pendingDecision, setPendingDecision] = useState<ApprovalDecision | null>(null);
  const [attempt, setAttempt] = useState(0);
  // The view epoch retires in-flight replies after a fatal denial or retry;
  // the applied sequence mirror drops snapshots older than the live view.
  const epoch = useRef(0);
  const appliedSequence = useRef(0);
  const keys = useRef(new Map<string, string>());
  const keyFor = (action: string) => {
    const existing = keys.current.get(action);
    if (existing) return existing;
    const created = newIdempotencyKey();
    keys.current.set(action, created);
    return created;
  };

  useEffect(() => {
    let current = true;
    let unsubscribe: (() => void) | null = null;
    const atIssue = epoch.current;
    const stale = () => !current || atIssue !== epoch.current;
    // A fatal denial retires the whole live view and starts a new view epoch;
    // replies issued earlier are dropped, and retry rebuilds from scratch.
    const retire = (cause: ErrorBody) => {
      if (stale()) return;
      epoch.current += 1;
      appliedSequence.current = 0;
      setRun(null);
      setEvents([]);
      setApprovalOverride(null);
      setNotice(null);
      setApprovalNotice(null);
      setPendingDecision(null);
      setError(cause);
    };
    const onItem = (page: EventsPage) => {
      if (stale()) return;
      if (page.type === "snapshot") {
        if (page.run.lastEventSequence < appliedSequence.current) return;
        appliedSequence.current = page.run.lastEventSequence;
        setRun({ summary: page.run, state: page.run.state, sequence: page.run.lastEventSequence });
        setEvents(page.events);
        setError(null);
      } else if (page.type === "error") {
        retire({ code: page.code, message: "" });
      } else {
        setEvents((existing) => mergeEvents(existing, page.events));
        setRun((currentRun) => (currentRun ? applyRunEvents(currentRun, page.events) : currentRun));
        for (const item of page.events) {
          if (item.sequence === appliedSequence.current + 1) appliedSequence.current = item.sequence;
          else if (item.sequence > appliedSequence.current + 1) break;
        }
      }
    };
    void data.subscribe(runId, null, onItem).then((off) => {
      if (stale()) {
        off();
        return;
      }
      unsubscribe = off;
    }, (cause) => retire(asErrorBody(cause)));
    void data.getRun(runId).then((reply) => {
      if (stale()) return;
      setError(null);
      appliedSequence.current = Math.max(appliedSequence.current, reply.lastEventSequence);
      setRun((currentRun) => newerSummary(currentRun, reply));
    }, (cause) => retire(asErrorBody(cause)));
    return () => {
      current = false;
      unsubscribe?.();
    };
  }, [data, runId, attempt]);

  const derived = useMemo(() => {
    const steps = new Map<WorkflowStep, StepStatus>();
    let files: DiffFile[] | null = null;
    let approval: ApprovalSummary | null = null;
    let title: string | null = null;
    const resolutions = new Map<string, ApprovalState>();
    for (const event of events) {
      const kind = event.kind;
      switch (kind.type) {
        case "workflowStep": steps.set(kind.step, kind.status); break;
        case "diffAvailable": files = kind.files; break;
        case "userMessage": title ??= kind.text; break;
        case "approvalRequested": approval = kind.approval; break;
        case "approvalResolved": resolutions.set(kind.approvalId, kind.state); break;
        default: break;
      }
    }
    if (approval !== null) {
      const resolved = resolutions.get(approval.approvalId);
      if (resolved !== undefined) approval = { ...approval, state: resolved };
    }
    return { steps, files, approval, title };
  }, [events]);
  const approval = derived.approval && approvalOverride?.approvalId === derived.approval.approvalId
    ? approvalOverride
    : derived.approval;

  async function respond(decision: ApprovalDecision) {
    if (!approval || pendingDecision !== null) return;
    const atIssue = epoch.current;
    setPendingDecision(decision);
    setApprovalNotice(null);
    try {
      const updated = await data.respondApproval(approval.approvalId, {
        decision,
        idempotencyKey: keyFor(`approval:${approval.approvalId}:${decision}`),
      });
      if (atIssue !== epoch.current) return;
      setApprovalOverride(updated);
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      setApprovalNotice(errorKey(asErrorBody(cause).code));
    } finally {
      setPendingDecision(null);
    }
  }

  async function stop() {
    if (!run || isTerminal(run.state)) return;
    const atIssue = epoch.current;
    setNotice(null);
    try {
      const updated = await data.stopRun(runId, { idempotencyKey: keyFor(`stop:${runId}`) });
      if (atIssue !== epoch.current) return;
      appliedSequence.current = Math.max(appliedSequence.current, updated.lastEventSequence);
      setRun((currentRun) => (currentRun ? newerSummary(currentRun, updated) : currentRun));
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      setNotice(errorKey(asErrorBody(cause).code));
    }
  }

  async function send(text: string) {
    const atIssue = epoch.current;
    setNotice(null);
    try {
      const updated = await data.postMessage(runId, { text, idempotencyKey: newIdempotencyKey() });
      if (atIssue !== epoch.current) return;
      appliedSequence.current = Math.max(appliedSequence.current, updated.lastEventSequence);
      setRun((currentRun) => (currentRun ? newerSummary(currentRun, updated) : currentRun));
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      setNotice(errorKey(asErrorBody(cause).code));
    }
  }

  if (error && run === null && events.length === 0) {
    return (
      <article className="run-detail">
        <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
        <StatusPanel title={t(errorKey(error.code))} icon="check">
          <button type="button" className="button" onClick={() => {
            epoch.current += 1;
            appliedSequence.current = 0;
            setAttempt((value) => value + 1);
          }}>{t("tryAgain")}</button>
        </StatusPanel>
      </article>
    );
  }
  const terminal = run !== null && isTerminal(run.state);
  return (
    <article className="run-detail">
      <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
      <header className="run-header">
        <div className="run-title">
          <h2>{derived.title ?? t("untitledRun")}</h2>
          {run && <span className="badge state-badge" data-state={run.state}>{t(runStateKey[run.state])}</span>}
        </div>
        {run && !terminal && <button type="button" className="button" onClick={stop}>{t("stopRun")}</button>}
      </header>
      {notice && <p className="run-notice" role="alert">{t(notice)}</p>}
      <WorkflowGraph steps={derived.steps} />
      <RunTimeline events={events} desktop={desktop} />
      {derived.files && <DiffViewer files={derived.files} />}
      {approval && <ApprovalCard approval={approval} onDecide={respond} pendingDecision={pendingDecision} notice={approvalNotice} />}
      <fieldset className="composer-locked" disabled={terminal}>
        <Composer onSend={send} />
      </fieldset>
    </article>
  );
}
