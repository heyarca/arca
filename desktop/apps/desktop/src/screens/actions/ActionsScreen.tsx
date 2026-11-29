import { useEffect, useState } from "react";
import { Icon } from "../../components/Icon";
import { StatusPanel } from "../../components/StatusPanel";
import type { DesktopData } from "../../data/contract";
import { asErrorBody, nativeHarnessData } from "../../data/harness";
import type { ErrorBody, HarnessData, RunListItem } from "../../data/harness";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import { errorKey, runStateKey } from "../../components/runs/labels";
import { NewRunForm } from "./NewRunForm";
import { RunDetail } from "./RunDetail";
import "../../styles/actions.css";

type Detail = { kind: "new" } | { kind: "run"; runId: string };

export function Actions({ harness = nativeHarnessData, desktop }: {
  harness?: HarnessData;
  desktop: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
}) {
  const { lang, t } = useLanguage();
  const [runs, setRuns] = useState<RunListItem[] | null>(null);
  const [error, setError] = useState<ErrorBody | null>(null);
  const [detail, setDetail] = useState<Detail>({ kind: "new" });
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

  if (runs === null) {
    return error ? (
      <>
        <header className="pane-header"><h1>{t("actions")}</h1></header>
        <StatusPanel title={t(errorKey(error.code))} icon="check">
          <button type="button" className="button" onClick={() => { setError(null); setAttempt((value) => value + 1); }}>{t("tryAgain")}</button>
        </StatusPanel>
      </>
    ) : <p className="loading" role="status">{t("loading")}</p>;
  }
  if (runs.length === 0) {
    return (
      <>
        <header className="pane-header"><h1>{t("actions")}</h1></header>
        <StatusPanel title={t("emptyRuns")} icon="check" />
        <div className="actions-empty">
          <NewRunForm data={harness} onCreated={(run, text) => {
            setRuns([{ run, title: text }]);
            setDetail({ kind: "run", runId: run.runId });
          }} />
        </div>
      </>
    );
  }
  const list = runs;
  return (
    <>
      <header className="pane-header"><h1>{t("actions")}</h1></header>
      <div className="split-pane actions-split" data-detail={detail.kind === "run"}>
        <section className="split-list">
          <div className="list-heading runs-heading">
            <h2>{t("recentRuns")}</h2>
            <button type="button" className={`button${detail.kind === "new" ? " primary" : ""}`}
              aria-pressed={detail.kind === "new" || undefined} onClick={() => setDetail({ kind: "new" })}>
              {t("newRun")}
            </button>
          </div>
          <ul className="action-list">
            {list.map(({ run, title }) => (
              <li key={run.runId}>
                <button type="button" className="list-button run-row"
                  aria-current={detail.kind === "run" && detail.runId === run.runId || undefined}
                  onClick={() => setDetail({ kind: "run", runId: run.runId })}>
                  <span className="run-row-main">
                    <strong>{title ?? t("untitledRun")}</strong>
                    <span className="run-meta">
                      <span className="badge state-badge" data-state={run.state}>{t(runStateKey[run.state])}</span>
                      <time dateTime={run.updatedAt}>{dateAndTime(run.updatedAt, lang)}</time>
                    </span>
                  </span>
                  <Icon name="chevron" />
                </button>
              </li>
            ))}
          </ul>
        </section>
        <section className="split-detail">
          {detail.kind === "run" ? (
            <RunDetail key={detail.runId} data={harness} desktop={desktop} runId={detail.runId}
              onBack={() => setDetail({ kind: "new" })} />
          ) : (
            <NewRunForm data={harness} onCreated={(run, text) => {
              setRuns((current) => [{ run, title: text }, ...(current ?? [])]);
              setDetail({ kind: "run", runId: run.runId });
            }} />
          )}
        </section>
      </div>
    </>
  );
}
