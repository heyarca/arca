import { useCallback, useEffect, useState } from "react";
import type { ComponentProps } from "react";
import { Icon } from "../../components/Icon";
import { Sample } from "../../components/Sample";
import { SwiftGlyph } from "../../components/SwiftGlyph";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { asErrorBody, nativeHarnessData } from "../../data/harness";
import type { ErrorBody, HarnessData, RunListItem, RunState, RunSummary } from "../../data/harness";
import { hasMemory, isOverdue, openOwnerPromises } from "../../data/memory";
import { samples } from "../../data/samples";
import { useMemoryIndex } from "../../data/useMemoryIndex";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import type { StringKey } from "../../strings/catalog";
import { errorKey, runStateKey } from "../../components/runs/labels";
import { NewRunForm } from "./NewRunForm";
import { deriveTaskTitle } from "../../data/taskTitle";
import { RunDetail } from "./RunDetail";
import "../../styles/actions.css";
import "../../styles/swift-actions.css";

// The segment groups follow the Swift MacActionsPane tabs; every real run
// state lands in exactly one group.
const segmentIds = ["needsYou", "running", "done"] as const;
type SegmentId = (typeof segmentIds)[number];
const segmentStates: Record<SegmentId, readonly RunState[]> = {
  needsYou: ["awaitingApproval", "needsReconciliation", "failed"],
  running: ["accepted", "queued", "running"],
  done: ["succeeded", "stopped"],
};
const watchedStates = [...segmentStates.running, ...segmentStates.done];
const segmentLabelKey: Record<SegmentId, StringKey> = {
  needsYou: "actionsUi.needsYou",
  running: "actionsUi.running",
  done: "actionsUi.done",
};
const segmentEmptyKey: Record<SegmentId, StringKey> = {
  needsYou: "actionsUi.emptyNeedsYou",
  running: "actionsUi.emptyRunning",
  done: "actionsUi.emptyDone",
};
type MeetingRunTarget = { kind: "draft"; text: string; promiseKey: string } | { kind: "run"; runId: string };
type GlyphName = ComponentProps<typeof SwiftGlyph>["name"];
// Swift card artwork per state (MacActionsPane.card): failed alerts, finished
// tasks use the done glyph, needs-user uses mail, everything else checklist.
const cardGlyph: Record<RunState, GlyphName> = {
  accepted: "checklist",
  queued: "checklist",
  running: "checklist",
  awaitingApproval: "mail",
  needsReconciliation: "checklist",
  failed: "alert",
  succeeded: "done",
  stopped: "done",
};
// Inset pill titles follow the Swift action verbs; "tryAgain" reuses the shared string.
const pillActionKey: Record<RunState, StringKey> = {
  accepted: "actionsUi.viewProgress",
  queued: "actionsUi.viewProgress",
  running: "actionsUi.viewProgress",
  awaitingApproval: "actionsUi.review",
  needsReconciliation: "actionsUi.review",
  failed: "tryAgain",
  succeeded: "actionsUi.viewResult",
  stopped: "actionsUi.viewDetails",
};

export function Actions({ harness = nativeHarnessData, desktop, onOpenPromise, meetingTarget, onTargetTaken }: {
  meetingTarget?: MeetingRunTarget | null;
  onTargetTaken?: () => void;
  harness?: HarnessData;
  desktop: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
  onOpenPromise?: (id: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [runs, setRuns] = useState<RunListItem[] | null>(null);
  const [error, setError] = useState<ErrorBody | null>(null);
  const [chosenSegment, setSegment] = useState<SegmentId>("needsYou");
  const [selectedId, setSelectedId] = useState<string | null>(meetingTarget?.kind === "run" ? meetingTarget.runId : null);
  const [linkedRun, setLinkedRun] = useState(meetingTarget?.kind === "run" ? meetingTarget.runId : null);
  const [formOpen, setFormOpen] = useState(meetingTarget?.kind === "draft");
  const [handoff, setHandoff] = useState(meetingTarget?.kind === "draft" ? meetingTarget.text : "");
  const [promiseKey, setPromiseKey] = useState(meetingTarget?.kind === "draft" ? meetingTarget.promiseKey : undefined);
  useEffect(() => { onTargetTaken?.(); }, [onTargetTaken]);
  const [handoffNonce, setHandoffNonce] = useState(0);
  const [handoffDraft, setHandoffDraft] = useState("");
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    void harness.listRuns().then((items) => {
      if (current) setRuns(items);
    }, (cause) => {
      if (current) setError(asErrorBody(cause));
    });
    return () => { current = false; };
  }, [harness, attempt]);

  function leaveMeeting() {
    setLinkedRun(null);
    setPromiseKey(undefined);
    setHandoff("");
  }

  // Returning from a run starts a fresh form. Clicking New run again keeps an unsent ordinary draft.
  function openForm() {
    if (promiseKey || !formOpen) {
      leaveMeeting();
      setHandoffNonce((value) => value + 1);
    }
    setSelectedId(null);
    setFormOpen(true);
  }

  // The hand-off composer only hands the text to the real form; a project is
  // still required before anything is created.
  function handOff() {
    const text = handoffDraft.trim();
    if (!text) return;
    leaveMeeting();
    setHandoff(text);
    setHandoffNonce((value) => value + 1);
    setSelectedId(null);
    setFormOpen(true);
    setHandoffDraft("");
  }

  function createRun(run: RunSummary, text: string) {
    if (promiseKey) localStorage.setItem(promiseKey, run.runId);
    leaveMeeting();
    setRuns((current) => [{ run, title: text }, ...(current ?? []).filter(row => row.run.runId !== run.runId)]);
    // A just-created run is in flight, so select the segment that shows it.
    setSegment("running");
    setSelectedId(run.runId);
    setFormOpen(false);
  }

  // The open run's applied state feeds its own list row; older replies never
  // move a row backwards. The callback stays stable so RunDetail notifies once
  // per applied change.
  const handleRunChange = useCallback((changed: RunSummary, derivedTitle: string | null) => {
    setRuns((current) => {
      if (current === null) return current;
      const index = current.findIndex(({ run }) => run.runId === changed.runId);
      if (index === -1) return current;
      const row = current[index]!;
      if (changed.lastEventSequence < row.run.lastEventSequence) return current;
      const title = deriveTaskTitle(row.title) ?? derivedTitle;
      if (changed.state === row.run.state && changed.lastEventSequence === row.run.lastEventSequence && title === row.title) return current;
      const next = current.slice();
      next[index] = {
        run: { ...row.run, state: changed.state, lastEventSequence: changed.lastEventSequence },
        title,
      };
      return next;
    });
  }, []);

  const memory = onOpenPromise && hasMemory(desktop) ? desktop : null;
  const { index, failed: memoryFailed } = useMemoryIndex(memory);
  const linkedState = linkedRun && runs?.find(row => row.run.runId === linkedRun)?.run.state;
  const segment = (linkedState && segmentIds.find(id => segmentStates[id].includes(linkedState))) || chosenSegment;
  const now = new Date();
  const promises = index ? openOwnerPromises(index, now) : [];
  const showSample = onOpenPromise && (!memory || (index && !index.entries.length && !index.promises.length
    && !index.decisions.length && !index.memoryCount));
  const promiseList = segment === "needsYou" && onOpenPromise && <>
    {promises.length > 0 && <ul className="swift-run-list" aria-label={t("memoryOpenPromises")}>
      {promises.map(promise => <li key={promise.id}>
        <button type="button" className="swift-run-card" onClick={() => onOpenPromise(promise.id)}>
          <span className="swift-caption"><SwiftGlyph name={isOverdue(promise, now) ? "alert" : "checklist"} />
            <span className="swift-caption-label">{promise.action}</span></span>
          <span className="swift-pill"><span className="swift-pill-muted">
            {t(isOverdue(promise, now) ? "memoryOverdue" : promise.promisorId === index?.ownerId ? "memoryIOwe" : "memoryOwedToMe")}
          </span></span>
        </button>
      </li>)}
    </ul>}
    {memoryFailed && <p className="swift-empty-list">{t("memoryUnavailable")}</p>}
    {memory && !index && !memoryFailed && <p className="loading" role="status">{t("loading")}</p>}
    {showSample && runs?.length === 0 && <Sample hint={t("questSampleHint")} label={t("questAll")}>
      <span className="swift-caption"><SwiftGlyph name="checklist" />{samples(lang).day.promise}</span>
    </Sample>}
  </>;
  const heading = t(onOpenPromise ? "questAll" : "actions");

  const pane = (
    <div className="swift-segments" role="group" aria-label={t("actionsUi.segmentGroup")}>
      {segmentIds.map((id) => (
        <button key={id} type="button" className="swift-segment"
          aria-pressed={segment === id || undefined} onClick={() => { leaveMeeting(); setSegment(id); setSelectedId(null); setFormOpen(false); }}>
          {t(segmentLabelKey[id])}
        </button>
      ))}
    </div>
  );

  const handoffComposer = (
    <form className="swift-handoff" onSubmit={(event) => { event.preventDefault(); handOff(); }}>
      <input type="text" className="swift-handoff-input" value={handoffDraft}
        placeholder={t("actionsUi.handoff")} aria-label={t("actionsUi.handoff")}
        onChange={(event) => setHandoffDraft(event.target.value)} />
      <button type="submit" className="swift-handoff-send" aria-label={t("actionsUi.handoffSend")}
        disabled={handoffDraft.trim().length === 0}>
        <Icon name="arrow" />
      </button>
    </form>
  );

  if (runs === null) {
    return (
      <div className="swift-actions">
        <div className="actions-split" data-detail={formOpen || !!linkedRun}>
          <section className="split-list">
            <div className="swift-heading"><h2>{heading}</h2></div>
            {pane}
            {promiseList}
          </section>
          <section className="split-detail">
            {error ? (
              <StatusPanel title={t(errorKey(error.code))} icon="check">
                <button type="button" className="button" onClick={() => { setError(null); setAttempt((value) => value + 1); }}>
                  {t("tryAgain")}
                </button>
              </StatusPanel>
            ) : (
              <p className="loading" role="status">{t("loading")}</p>
            )}
          </section>
        </div>
      </div>
    );
  }

  const visible = runs.filter(({ run }) => segmentStates[segment].includes(run.state));
  const selected = selectedId !== null ? runs.find(({ run }) => run.runId === selectedId) : undefined;
  const selectedVisible = selected !== undefined && segmentStates[segment].includes(selected.run.state);
  // Like MacActionsPane.active, a watched in-progress or finished run stays on
  // screen in a non-Done segment, and an unselected or stranded view falls back
  // to the first visible card unless the New run form was chosen explicitly.
  const selectedSticky = selected !== undefined && segment !== "done"
    && watchedStates.includes(selected.run.state);
  const activeRunId = linkedRun ?? (selected !== undefined && (selectedVisible || selectedSticky)
    ? selected.run.runId
    : formOpen ? null : visible[0]?.run.runId ?? null);

  return (
    <div className="swift-actions">
      <div className="actions-split" data-detail={activeRunId !== null || formOpen}>
        <section className="split-list">
          <div className="swift-heading">
            <h2>{heading}</h2>
            <button type="button" className={`button${formOpen ? " primary" : ""}`}
              aria-pressed={formOpen || undefined} onClick={openForm}>
              {t("newRun")}
            </button>
          </div>
          {pane}
          {promiseList}
          {runs.length === 0 ? (
            <p className="swift-empty-list">{t("emptyRuns")}</p>
          ) : visible.length === 0 ? (
            <p className="swift-empty-list">{t(segmentEmptyKey[segment])}</p>
          ) : (
            <ul className="swift-run-list" aria-label={t("actionsUi.runList")}>
              {visible.map(({ run, title }) => (
                <li key={run.runId}>
                  <button type="button" className="swift-run-card"
                    aria-current={activeRunId === run.runId || undefined}
                    onClick={() => { leaveMeeting(); setSelectedId(run.runId); setFormOpen(false); }}>
                    <span className="swift-caption">
                      <SwiftGlyph name={cardGlyph[run.state]} />
                      <span className="swift-caption-label">{deriveTaskTitle(title) ?? t("untitledRun")}</span>
                      <span className="swift-caption-trailing">{run.projectId}{t("actionsUi.separator")}<time dateTime={run.updatedAt}>{dateAndTime(run.updatedAt, lang)}</time></span>
                    </span>
                    <span className="swift-pill">
                      <span className="swift-pill-muted" data-state={run.state}>{t(runStateKey[run.state])}</span>
                      {t("actionsUi.separator")}
                      <span className="swift-pill-action">{t(pillActionKey[run.state])}</span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {handoffComposer}
        </section>
        <section className="split-detail">
          {activeRunId !== null ? (
            <RunDetail key={activeRunId} data={harness} desktop={desktop} runId={activeRunId}
              onBack={openForm} onRunChange={handleRunChange} />
          ) : formOpen || runs.length === 0 ? (
            <NewRunForm key={handoffNonce} data={harness} promiseKey={promiseKey} initialDraft={handoff} onCreated={createRun} />
          ) : (
            <div className="swift-empty-detail">
              <header className="swift-detail-head">
                <span className="swift-pill">{t(segmentLabelKey[segment])}</span>
              </header>
              <div className="swift-empty-body">
                <p>{t("actionsUi.chooseRun")}</p>
              </div>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
