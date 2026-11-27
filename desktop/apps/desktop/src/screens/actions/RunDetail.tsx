import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { Composer } from "../../components/Composer";
import { Icon } from "../../components/Icon";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { asErrorBody, isTerminal, mergeEvents, newIdempotencyKey } from "../../data/harness";
import type {
  ApprovalDecision, ApprovalState, ApprovalSummary, DiffFile, ErrorBody, EventsPage, HarnessData,
  LiveRun, RunEvent, RunSummary, StepStatus, WorkflowStep,
} from "../../data/harness";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { ApprovalCard } from "../../components/runs/ApprovalCard";
import { DiffViewer } from "../../components/runs/DiffViewer";
import { RunTimeline } from "../../components/runs/RunTimeline";
import { WorkflowGraph } from "../../components/runs/WorkflowGraph";
import { errorKey, runStateKey } from "../../components/runs/labels";

type Desktop = Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;

// One reducer owns the whole run view. Its rules: events from the current
// epoch always merge by sequence with dedupe; a snapshot older than the
// applied sequence only contributes its events and never lowers the watermark;
// replies only move the run forward; a pending approval decision belongs to
// its request id and only that id's reply settles it.
type RunViewState = {
  run: LiveRun | null;
  events: RunEvent[];
  sequence: number;
  error: ErrorBody | null;
  approvalOverride: ApprovalSummary | null;
  notice: StringKey | null;
  approvalNotice: StringKey | null;
  pending: { decision: ApprovalDecision; requestId: string } | null;
  resolvedApprovals: string[];
};

type RunViewAction =
  | { type: "snapshot"; page: Extract<EventsPage, { type: "snapshot" }> }
  | { type: "events"; page: Extract<EventsPage, { type: "events" }> }
  | { type: "retire"; cause: ErrorBody }
  | { type: "retry" }
  | { type: "runReply"; summary: RunSummary }
  | { type: "actionReply"; summary: RunSummary }
  | { type: "notice"; notice: StringKey | null }
  | { type: "decisionPending"; decision: ApprovalDecision; requestId: string }
  | { type: "decisionCompleted"; requestId: string; updated: ApprovalSummary }
  | { type: "decisionFailed"; requestId: string; notice: StringKey };

function emptyRunView(): RunViewState {
  return { run: null, events: [], sequence: 0, error: null, approvalOverride: null, notice: null, approvalNotice: null, pending: null, resolvedApprovals: [] };
}

// A sequenced approval outcome always wins over a reply-based override:
// applying one records the id and drops that id's reply placeholder.
function sequencedOutcomes(state: RunViewState, incoming: RunEvent[]): RunViewState {
  let resolved = state.resolvedApprovals;
  let override = state.approvalOverride;
  for (const event of incoming) {
    if (event.kind.type !== "approvalResolved") continue;
    if (!resolved.includes(event.kind.approvalId)) resolved = [...resolved, event.kind.approvalId];
    if (override?.approvalId === event.kind.approvalId) override = null;
  }
  if (resolved === state.resolvedApprovals && override === state.approvalOverride) return state;
  return { ...state, resolvedApprovals: resolved, approvalOverride: override };
}

function applyEvents(state: RunViewState): RunViewState {
  let { sequence, run } = state;
  for (const event of state.events) {
    if (event.sequence <= sequence) continue;
    if (event.sequence > sequence + 1) break;
    if (event.kind.type === "stateChanged" && run !== null) run = { ...run, state: event.kind.to };
    sequence = event.sequence;
  }
  return { ...state, sequence, run };
}

function runViewReducer(state: RunViewState, action: RunViewAction): RunViewState {
  switch (action.type) {
    case "snapshot": {
      if (action.page.run.lastEventSequence < state.sequence) {
        return sequencedOutcomes({ ...state, events: mergeEvents(state.events, action.page.events) }, action.page.events);
      }
      return sequencedOutcomes(applyEvents({
        ...state,
        events: action.page.events,
        run: { summary: action.page.run, state: action.page.run.state },
        sequence: action.page.run.lastEventSequence,
        error: null,
      }), action.page.events);
    }
    case "events":
      return sequencedOutcomes(applyEvents({ ...state, events: mergeEvents(state.events, action.page.events) }), action.page.events);
    case "retire":
      return { ...emptyRunView(), error: action.cause };
    case "retry":
      return { ...emptyRunView(), error: state.error };
    case "runReply": {
      if (action.summary.lastEventSequence < state.sequence) {
        return { ...state, error: null };
      }
      return {
        ...state,
        error: null,
        sequence: Math.max(state.sequence, action.summary.lastEventSequence),
        run: { summary: action.summary, state: action.summary.state },
      };
    }
    case "actionReply": {
      if (state.run === null || action.summary.lastEventSequence < state.sequence) return state;
      return {
        ...state,
        sequence: Math.max(state.sequence, action.summary.lastEventSequence),
        run: { summary: action.summary, state: action.summary.state },
      };
    }
    case "notice":
      return { ...state, notice: action.notice };
    case "decisionPending":
      return { ...state, pending: { decision: action.decision, requestId: action.requestId }, approvalNotice: null };
    case "decisionCompleted": {
      if (state.pending?.requestId !== action.requestId) return state;
      if (state.resolvedApprovals.includes(action.updated.approvalId)) return { ...state, pending: null };
      return { ...state, pending: null, approvalOverride: action.updated };
    }
    case "decisionFailed":
      if (state.pending?.requestId !== action.requestId) return state;
      return { ...state, pending: null, approvalNotice: action.notice };
  }
}

export function RunDetail({ data, desktop, runId, onBack }: {
  data: HarnessData; desktop: Desktop; runId: string; onBack: () => void;
}) {
  const { t } = useLanguage();
  const [view, dispatch] = useReducer(runViewReducer, null, emptyRunView);
  const [attempt, setAttempt] = useState(0);
  const epoch = useRef(0);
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
    // A fatal denial retires the whole live view, detaches the stream and
    // starts a new view epoch; replies issued earlier are dropped.
    const retire = (cause: ErrorBody) => {
      if (stale()) return;
      epoch.current += 1;
      unsubscribe?.();
      unsubscribe = null;
      dispatch({ type: "retire", cause });
    };
    const onItem = (page: EventsPage) => {
      if (stale()) return;
      if (page.type === "error") retire({ code: page.code, message: "" });
      else dispatch(page.type === "snapshot" ? { type: "snapshot", page } : { type: "events", page });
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
      dispatch({ type: "runReply", summary: reply });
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
    for (const event of view.events) {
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
  }, [view.events]);
  const approval = derived.approval && view.approvalOverride?.approvalId === derived.approval.approvalId
    ? view.approvalOverride
    : derived.approval;

  async function respond(decision: ApprovalDecision) {
    if (!approval || view.pending !== null) return;
    const atIssue = epoch.current;
    const requestId = newIdempotencyKey();
    dispatch({ type: "decisionPending", decision, requestId });
    try {
      const updated = await data.respondApproval(approval.approvalId, {
        decision,
        idempotencyKey: keyFor(`approval:${approval.approvalId}:${decision}`),
      });
      if (atIssue !== epoch.current) return;
      dispatch({ type: "decisionCompleted", requestId, updated });
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      dispatch({ type: "decisionFailed", requestId, notice: errorKey(asErrorBody(cause).code) });
    }
  }

  async function stop() {
    if (!view.run || isTerminal(view.run.state)) return;
    const atIssue = epoch.current;
    dispatch({ type: "notice", notice: null });
    try {
      const updated = await data.stopRun(runId, { idempotencyKey: keyFor(`stop:${runId}`) });
      if (atIssue !== epoch.current) return;
      dispatch({ type: "actionReply", summary: updated });
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      dispatch({ type: "notice", notice: errorKey(asErrorBody(cause).code) });
    }
  }

  async function send(text: string) {
    const atIssue = epoch.current;
    dispatch({ type: "notice", notice: null });
    try {
      const updated = await data.postMessage(runId, { text, idempotencyKey: newIdempotencyKey() });
      if (atIssue !== epoch.current) return;
      dispatch({ type: "actionReply", summary: updated });
    } catch (cause) {
      if (atIssue !== epoch.current) return;
      dispatch({ type: "notice", notice: errorKey(asErrorBody(cause).code) });
    }
  }

  if (view.error && view.run === null && view.events.length === 0) {
    return (
      <article className="run-detail">
        <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
        <StatusPanel title={t(errorKey(view.error.code))} icon="check">
          <button type="button" className="button" onClick={() => {
            epoch.current += 1;
            dispatch({ type: "retry" });
            setAttempt((value) => value + 1);
          }}>{t("tryAgain")}</button>
        </StatusPanel>
      </article>
    );
  }
  const terminal = view.run !== null && isTerminal(view.run.state);
  return (
    <article className="run-detail">
      <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
      <header className="run-header">
        <div className="run-title">
          <h2>{derived.title ?? t("untitledRun")}</h2>
          {view.run && <span className="badge state-badge" data-state={view.run.state}>{t(runStateKey[view.run.state])}</span>}
        </div>
        {view.run && !terminal && <button type="button" className="button" onClick={stop}>{t("stopRun")}</button>}
      </header>
      {view.notice && <p className="run-notice" role="alert">{t(view.notice)}</p>}
      <WorkflowGraph steps={derived.steps} />
      <RunTimeline events={view.events} desktop={desktop} />
      {derived.files && <DiffViewer files={derived.files} />}
      {approval && <ApprovalCard approval={approval} onDecide={respond} pendingDecision={view.pending?.decision ?? null} notice={view.approvalNotice} />}
      <fieldset className="composer-locked" disabled={terminal}>
        <Composer onSend={send} />
      </fieldset>
    </article>
  );
}
