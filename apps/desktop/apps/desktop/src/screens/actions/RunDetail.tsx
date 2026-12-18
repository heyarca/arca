import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { Composer } from "../../components/Composer";
import { Icon } from "../../components/Icon";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { approvalRank, asErrorBody, isTerminal, mergeEvents, newIdempotencyKey } from "../../data/harness";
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
import { useCurrentOwnerGeneration } from "../../data/ownerGeneration";
import { deriveTaskTitle } from "../../data/taskTitle";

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
  notice: StringKey | null;
  approvalNotice: StringKey | null;
  pending: { decision: ApprovalDecision; requestId: string } | null;
  outcomes: Record<string, ApprovalState>;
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
  return { run: null, events: [], sequence: 0, error: null, outcomes: {}, notice: null, approvalNotice: null, pending: null };
}

// Any source may only move an approval to a higher lifecycle rank; it never
// lowers or moves sideways between final states (pending 0, approved 1,
// executing 2, final 3).
function advanceOutcome(state: RunViewState, approvalId: string, nextState: ApprovalState): RunViewState {
  const current = state.outcomes[approvalId];
  if (current !== undefined && approvalRank(nextState) <= approvalRank(current)) return state;
  return { ...state, outcomes: { ...state.outcomes, [approvalId]: nextState } };
}

function sequencedOutcomes(state: RunViewState, incoming: RunEvent[]): RunViewState {
  let next = state;
  for (const event of incoming) {
    if (event.kind.type === "approvalResolved") next = advanceOutcome(next, event.kind.approvalId, event.kind.state);
  }
  return next;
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
      return { ...advanceOutcome(state, action.updated.approvalId, action.updated.state), pending: null };
    }
    case "decisionFailed":
      if (state.pending?.requestId !== action.requestId) return state;
      return { ...state, pending: null, approvalNotice: action.notice };
  }
}

export function RunDetail({ data, desktop, runId, onBack, onRunChange }: {
  data: HarnessData; desktop: Desktop; runId: string; onBack: () => void;
  // Presentation-only notification of the applied run state for the list pane;
  // the reducer, requests and epoch fences are unaffected.
  onRunChange?: (summary: RunSummary, title: string | null) => void;
}) {
  const { t } = useLanguage();
  const [view, dispatch] = useReducer(runViewReducer, null, emptyRunView);
  const [attempt, setAttempt] = useState(0);
  // The run view fences every page against the sign-in owner generation it holds.
  const ownerGeneration = useCurrentOwnerGeneration();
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
      // A page enqueued by a superseded owner is dropped before it reaches the view.
      // Untagged pages only come from test fixtures.
      if (ownerGeneration !== null && page.ownerGeneration !== undefined && page.ownerGeneration !== ownerGeneration) {
        return;
      }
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
  }, [data, runId, attempt, ownerGeneration]);

  const derived = useMemo(() => {
    const steps = new Map<WorkflowStep, StepStatus>();
    let files: DiffFile[] | null = null;
    let approval: ApprovalSummary | null = null;
    let prompt: string | null = null;
    let reply: string | null = null;
    let prTitle: string | null = null;
    const resolutions = new Map<string, ApprovalState>();
    for (const event of view.events) {
      const kind = event.kind;
      switch (kind.type) {
        case "workflowStep": steps.set(kind.step, kind.status); break;
        case "diffAvailable": files = kind.files; break;
        case "userMessage": if (deriveTaskTitle(kind.text)) prompt ??= kind.text; break;
        case "agentMessage": if (deriveTaskTitle(kind.text)) reply ??= kind.text; break;
        case "approvalRequested":
          approval = kind.approval;
          if (kind.approval.action.type === "draftPullRequest") prTitle ??= kind.approval.action.title;
          break;
        case "approvalResolved": resolutions.set(kind.approvalId, kind.state); break;
        default: break;
      }
    }
    if (approval !== null) {
      const resolved = resolutions.get(approval.approvalId);
      if (resolved !== undefined) approval = { ...approval, state: resolved };
    }
    return { steps, files, approval, title: deriveTaskTitle(prompt, prTitle, reply) };
  }, [view.events]);
  const approval = useMemo(() => {
    if (!derived.approval) return null;
    const outcome = view.outcomes[derived.approval.approvalId];
    if (outcome !== undefined && approvalRank(outcome) > approvalRank(derived.approval.state)) {
      return { ...derived.approval, state: outcome };
    }
    return derived.approval;
  }, [derived.approval, view.outcomes]);

  // The list pane mirrors the run state this view has actually applied.
  const liveRun = view.run;
  useEffect(() => {
    if (!onRunChange || liveRun === null) return;
    onRunChange({ ...liveRun.summary, state: liveRun.state, lastEventSequence: view.sequence }, derived.title);
  }, [onRunChange, liveRun, view.sequence, derived.title]);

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
        <header className="run-header">
          <button type="button" className="detail-back" aria-label={t("back")} onClick={onBack}><Icon name="back" /></button>
        </header>
        <div className="run-body">
          <StatusPanel title={t(errorKey(view.error.code))} icon="check">
            <button type="button" className="button" onClick={() => {
              epoch.current += 1;
              dispatch({ type: "retry" });
              setAttempt((value) => value + 1);
            }}>{t("tryAgain")}</button>
          </StatusPanel>
        </div>
      </article>
    );
  }
  const terminal = view.run !== null && isTerminal(view.run.state);
  return (
    <article className="run-detail">
      <header className="run-header">
        <button type="button" className="detail-back" aria-label={t("back")} onClick={onBack}><Icon name="back" /></button>
        <div className="run-title">
          <h2 className="detail-title-pill">{derived.title ?? t("untitledRun")}</h2>
          {view.run && <span className="badge state-badge" data-state={view.run.state}>{t(runStateKey[view.run.state])}</span>}
        </div>
        {view.run && !terminal && <button type="button" className="detail-stop" onClick={stop}>{t("stopRun")}</button>}
      </header>
      {view.notice && <p className="run-notice" role="alert">{t(view.notice)}</p>}
      <div className="run-body">
        <WorkflowGraph steps={derived.steps} />
        <RunTimeline events={view.events} desktop={desktop} />
        {derived.files && <DiffViewer files={derived.files} />}
        {approval && <ApprovalCard approval={approval} onDecide={respond} pendingDecision={view.pending?.decision ?? null} notice={view.approvalNotice} />}
        <fieldset className="composer-locked" disabled={terminal}>
          <Composer onSend={send} />
        </fieldset>
      </div>
    </article>
  );
}
