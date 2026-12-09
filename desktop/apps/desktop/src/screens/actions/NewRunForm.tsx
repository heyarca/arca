import { useState } from "react";
import { Composer } from "../../components/Composer";
import { asErrorBody, newIdempotencyKey } from "../../data/harness";
import type { HarnessData, RunSummary } from "../../data/harness";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { errorKey } from "../../components/runs/labels";

export function NewRunForm({ data, onCreated, promiseKey, initialDraft = "" }: {
  data: HarnessData;
  onCreated: (run: RunSummary, text: string) => void;
  initialDraft?: string;
  promiseKey?: string;
}) {
  const { t } = useLanguage();
  const [project, setProject] = useState("");
  const [missingProject, setMissingProject] = useState(false);
  const [error, setError] = useState<StringKey | null>(null);
  const [busy, setBusy] = useState(false);

  async function send(text: string) {
    const projectId = project.trim();
    if (!projectId) {
      setMissingProject(true);
      return false;
    }
    setMissingProject(false);
    setError(null);
    setBusy(true);
    try {
      const run = await data.createRun(projectId, text, promiseKey ?? newIdempotencyKey());
      onCreated(run, text);
      return true;
    } catch (cause) {
      setError(errorKey(asErrorBody(cause).code));
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card new-run" aria-label={t("newRun")}>
      <label className="project-field">
        <span>{t("project")}</span>
        <input type="text" value={project} placeholder={t("projectPlaceholder")}
          onChange={(event) => { setProject(event.target.value); setMissingProject(false); }} />
      </label>
      {missingProject && <p role="alert">{t("projectRequired")}</p>}
      {error && <p role="alert">{t(error)}</p>}
      {data.supportsRuns === false && <p role="status">{t("meetingRunNeedsHarness")}</p>}
      <fieldset className="composer-locked" disabled={busy || data.supportsRuns === false}>
        <Composer onSend={send} initialDraft={initialDraft} />
      </fieldset>
    </section>
  );
}
