import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../components/Icon";
import type { IconName } from "../../components/Icon";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { asErrorBody, nativeHarnessData } from "../../data/harness";
import type { ErrorBody, HarnessData, RunListItem, RunState, RunSummary } from "../../data/harness";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import type { StringKey } from "../../strings/catalog";
import { errorKey, runStateKey } from "../../components/runs/labels";
import { NewRunForm } from "./NewRunForm";
import { RunDetail } from "./RunDetail";
import "../../styles/actions.css";
import "../../styles/swift-actions.css";

type Detail = { kind: "new" } | { kind: "run"; runId: string };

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
const segmentGlyph: Record<SegmentId, IconName> = { needsYou: "note", running: "sync", done: "check" };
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

// Open on the first segment that has content; an empty list lands on Needs you.
function initialSegment(runs: RunListItem[]): SegmentId {
  for (const id of segmentIds) {
    if (runs.some(({ run }) => segmentStates[id].includes(run.state))) return id;
  }
  return "needsYou";
}

export function Actions({ harness = nativeHarnessData, desktop }: {
  harness?: HarnessData;
  desktop: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
}) {
  const { lang, t } = useLanguage();
  const [runs, setRuns] = useState<RunListItem[] | null>(null);
  const [error, setError] = useState<ErrorBody | null>(null);
  const [segment, setSegment] = useState<SegmentId>("needsYou");
  const [detail, setDetail] = useState<Detail>({ kind: "new" });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    void harness.listRuns().then((items) => {
      if (!current) return;
      setRuns(items);
      setSegment(initialSegment(items));
    }, (cause) => {
      if (current) setError(asErrorBody(cause));
    });
    return () => { current = false; };
  }, [harness, attempt]);

  function createRun(run: RunSummary, text: string) {
    setRuns((current) => [{ run, title: text }, ...(current ?? [])]);
    // A just-created run is in flight, so select the segment that shows it.
    setSegment("running");
    setDetail({ kind: "run", runId: run.runId });
  }

  // The open run's applied state feeds its own list row; older replies never
  // move a row backwards. The callback stays stable so RunDetail notifies once
  // per applied change.
  const handleRunChange = useCallback((changed: RunSummary) => {
    setRuns((current) => {
      if (current === null) return current;
      const index = current.findIndex(({ run }) => run.runId === changed.runId);
      if (index === -1) return current;
      const row = current[index]!;
      if (changed.lastEventSequence < row.run.lastEventSequence) return current;
      if (changed.state === row.run.state && changed.lastEventSequence === row.run.lastEventSequence) return current;
      const next = current.slice();
      next[index] = {
        run: { ...row.run, state: changed.state, lastEventSequence: changed.lastEventSequence },
        title: row.title,
      };
      return next;
    });
  }, []);

  const pane = (
    <div className="swift-segments" role="group" aria-label={t("actionsUi.segmentGroup")}>
      {segmentIds.map((id) => (
        <button key={id} type="button" className="swift-segment"
          aria-pressed={segment === id || undefined} onClick={() => setSegment(id)}>
          {t(segmentLabelKey[id])}
        </button>
      ))}
    </div>
  );

  if (runs === null) {
    return (
      <div className="swift-actions">
        <div className="actions-split" data-detail="false">
          <section className="split-list">
            <div className="swift-heading"><h2>{t("actions")}</h2></div>
            {pane}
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
  const selected = detail.kind === "run" ? runs.find(({ run }) => run.runId === detail.runId) : undefined;
  const selectedVisible = selected !== undefined && segmentStates[segment].includes(selected.run.state);
  // Like MacActionsPane.active, a watched in-progress or finished run stays on
  // screen when another non-Done segment is shown.
  const selectedSticky = selected !== undefined && segment !== "done"
    && watchedStates.includes(selected.run.state);
  const openRun = detail.kind === "run" && (selectedVisible || selectedSticky);

  return (
    <div className="swift-actions">
      <div className="actions-split" data-detail={detail.kind === "run"}>
        <section className="split-list">
          <div className="swift-heading">
            <h2>{t("actions")}</h2>
            <button type="button" className={`button${detail.kind === "new" ? " primary" : ""}`}
              aria-pressed={detail.kind === "new" || undefined} onClick={() => setDetail({ kind: "new" })}>
              {t("newRun")}
            </button>
          </div>
          {pane}
          {runs.length === 0 ? (
            <p className="swift-empty-list">{t("emptyRuns")}</p>
          ) : visible.length === 0 ? (
            <p className="swift-empty-list">{t(segmentEmptyKey[segment])}</p>
          ) : (
            <ul className="swift-run-list" aria-label={t("actionsUi.runList")}>
              {visible.map(({ run, title }) => (
                <li key={run.runId}>
                  <button type="button" className="swift-run-card"
                    aria-current={detail.kind === "run" && detail.runId === run.runId || undefined}
                    onClick={() => setDetail({ kind: "run", runId: run.runId })}>
                    <span className="swift-caption">
                      <Icon name={segmentGlyph[segment]} />
                      <span className="swift-caption-label">{title ?? t("untitledRun")}</span>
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
        </section>
        <section className="split-detail">
          {openRun && detail.kind === "run" ? (
            <RunDetail key={detail.runId} data={harness} desktop={desktop} runId={detail.runId}
              onBack={() => setDetail({ kind: "new" })} onRunChange={handleRunChange} />
          ) : detail.kind === "new" ? (
            <NewRunForm data={harness} onCreated={createRun} />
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
