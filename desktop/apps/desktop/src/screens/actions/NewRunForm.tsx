import { useState } from "react";
import { Composer } from "../../components/Composer";
import { asErrorBody, newIdempotencyKey } from "../../data/harness";
import type { HarnessData, RunSummary } from "../../data/harness";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { errorKey } from "../../components/runs/labels";

export function NewRunForm({ data, onCreated, initialDraft = "" }: {
  data: HarnessData;
  onCreated: (run: RunSummary, text: string) => void;
  initialDraft?: string;
}) {
  const { t } = useLanguage();
  const [project, setProject] = useState("");
  const [missingProject, setMissingProject] = useState(false);
  const [error, setError] = useState<StringKey | null>(null);
  const [busy, setBusy] = useState(false);

  function send(text: string) {
    const projectId = project.trim();
    if (!projectId) {
      setMissingProject(true);
      return false;
    }
    setMissingProject(false);
    setError(null);
    setBusy(true);
    void data.createRun(projectId, text, newIdempotencyKey()).then(
      (run) => onCreated(run, text),
      (cause) => setError(errorKey(asErrorBody(cause).code)),
    ).finally(() => setBusy(false));
    return true;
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
      <fieldset className="composer-locked" disabled={busy}>
        <Composer onSend={send} initialDraft={initialDraft} />
      </fieldset>
    </section>
  );
}
