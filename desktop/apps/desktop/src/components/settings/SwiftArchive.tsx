import { useEffect, useId, useRef, useState } from "react";
import type { LegacyArchiveBackup, LegacyArchiveData, LegacyArchiveMigration, LegacyArchiveReview } from "../../data/legacyArchive";
import { formatBytes } from "../../data/admin";
import { useLanguage } from "../../strings/language";
import { dateAndTime } from "../../strings/format";
import "../../styles/settings-admin.css";
import "../../styles/swift-archive.css";

const failures = {
  inspect: "archive.inspectFailed",
  migrate: "archive.migrateFailed",
  backup: "archive.backupFailed",
} as const;
type Operation = keyof typeof failures;
const statuses = { saved: "archive.saved", noBackups: "archive.noBackups" } as const;
const totals = ["added", "withoutAudio", "skipped", "failed", "retainedOnly"] as const;

export function SwiftArchive({ api, account, onOpenLibrary }: {
  api: LegacyArchiveData;
  account: string;
  onOpenLibrary?: () => void;
}) {
  const { lang, t } = useLanguage();
  const [review, setReview] = useState<LegacyArchiveReview>();
  const [result, setResult] = useState<LegacyArchiveMigration>();
  const [recovery, setRecovery] = useState<{ backups: LegacyArchiveBackup[]; selectedId?: string }>();
  const [notice, setNotice] = useState<Operation | keyof typeof statuses>();
  const [operation, setOperation] = useState<Operation>();
  const titleId = useId();
  const generation = useRef(0);
  const pending = useRef<string | null>(null);
  useEffect(() => () => {
    ++generation.current;
    if (pending.current) void api.discard(pending.current).catch(() => {});
    pending.current = null;
  }, [api]);

  async function run<T>(kind: Operation, request: () => Promise<T>, apply: (value: T) => void, stale?: (value: T) => void) {
    if (operation) return;
    const epoch = generation.current;
    setOperation(kind);
    setNotice(undefined);
    try {
      const value = await request();
      if (generation.current === epoch) apply(value); else stale?.(value);
    } catch {
      if (generation.current === epoch) setNotice(kind);
    } finally {
      if (generation.current === epoch) setOperation(undefined);
    }
  }

  const discard = (id: string) => api.discard(id).catch(() => {});
  const pick = () => run("inspect", api.inspect, value => {
    if (value) {
      pending.current = value.reviewId;
      setReview(value);
    }
  }, value => { if (value) void discard(value.reviewId); });
  function cancel() {
    if (pending.current) void discard(pending.current);
    pending.current = null;
    setReview(undefined);
  }
  function migrate(value: LegacyArchiveReview) {
    if (operation || value.recordingCount === 0) return;
    pending.current = null;
    setReview(undefined);
    setResult(undefined);
    setRecovery(undefined);
    void run("migrate", () => api.migrate(value.reviewId), setResult);
  }
  const backupId = result?.archiveId ?? recovery?.selectedId ?? recovery?.backups[0]?.id;
  function saveBackup() {
    const epoch = generation.current;
    void run("backup", async () => {
      if (backupId) return api.exportOriginal(backupId);
      const backups = await api.listBackups();
      if (generation.current !== epoch) return "cancelled";
      const [first] = backups;
      return first && backups.length === 1 ? api.exportOriginal(first.id) : backups;
    }, value => {
      if (value === "saved") setNotice("saved");
      else if (Array.isArray(value)) {
        if (value.length) setRecovery({ backups: value });
        else setNotice("noBackups");
      }
    });
  }
  const formatCount = (count: number) => count.toLocaleString(lang);
  const status = notice === "saved" || notice === "noBackups";
  return <section className="sa-section swift-archive" aria-labelledby={titleId} aria-busy={!!operation}>
    <h3 id={titleId}>{t("archive.title")}</h3>
    {notice && <p role={status ? "status" : "alert"} className={status ? "sa-note" : "sa-error"}>
      {t(status ? statuses[notice] : failures[notice])}
    </p>}
    {review ? <div className="archive-review">
      <dl className="archive-review-accounts">
        <div><dt>{t("archive.source")}</dt><dd>
          {[review.account.name, review.account.email || review.account.id].filter(Boolean).join(", ")}
          <small>{dateAndTime(new Date(review.createdAt).toISOString(), lang)}</small>
        </dd></div>
        <div><dt>{t("archive.destination")}</dt><dd>{t("archive.localLibrary")}<small>{account}</small></dd></div>
      </dl>
      <p className="sa-note">{t("archive.counts").replace("{recordings}", formatCount(review.recordingCount))
        .replace("{items}", formatCount(review.entryCount)).replace("{files}", formatCount(review.fileCount))
        .replace("{size}", formatBytes(review.byteCount))}</p>
      <p>{t("archive.confirmHelp")}</p>
      <p className="sa-note">{t("archive.backupHelp")}</p>
      {review.dispositions.length > 0 && <details>
        <summary>{t("archive.dispositions")}</summary>
        <ul>{review.dispositions.map(d => <li key={d.collection}><strong>{d.collection}</strong> {t(`archive.${d.mode}`)}<small>{d.reason}</small></li>)}</ul>
      </details>}
      {review.recordingCount === 0 && <p role="status" className="sa-note">{t("archive.noRecordings")}</p>}
      <div className="sa-actions">
        <button type="button" className="button" onClick={cancel} autoFocus>{t("cancel")}</button>
        <button type="button" className="button primary" disabled={review.recordingCount === 0} onClick={() => migrate(review)}>{t("archive.migrate")}</button>
      </div>
    </div> : <>
      {operation === "migrate" ? <p role="status" className="sa-note">{t("saImporting")}</p> : result ? <>
        <p role="status" className="archive-result-title">{t(result.failed > 0 ? "archive.partial" : result.added > 0 ? "archive.complete" : "archive.noNew")}</p>
        <dl className="archive-totals">{totals.map(key => <div key={key}>
          <dt>{t(`archive.${key}`)}</dt><dd>{formatCount(result[key])}</dd>
        </div>)}</dl>
        {result.failed > 0 && <p className="sa-note">{t("archive.retryHelp")}</p>}
        {result.skipped > 0 && <p className="sa-note">{t("archive.skippedHelp")}</p>}
      </> : <p className="sa-note">{t("archive.help")}</p>}
      {recovery && <label className="sa-field">
        {t("archive.chooseBackup")}
        <select className="sa-input" value={backupId} disabled={!!operation} autoFocus
          onChange={event => setRecovery({ ...recovery, selectedId: event.currentTarget.value })}>
          {recovery.backups.map((backup, index) => <option key={backup.id} value={backup.id}>
            {t("archive.backupOption").replace("{number}", formatCount(index + 1))
              .replace("{date}", dateAndTime(new Date(backup.retainedAt).toISOString(), lang))}
          </option>)}
        </select>
      </label>}
      <div className="sa-actions">
        {result && result.added > 0 && onOpenLibrary && <button type="button" className="button primary" disabled={!!operation}
          onClick={() => onOpenLibrary()}>{t("archive.openLibrary")}</button>}
        <button type="button" className="button" disabled={!!operation} onClick={() => void pick()}>
          {t(operation === "inspect" ? "archive.checking" : result ? "archive.pickAgain" : "archive.pick")}
        </button>
        <button type="button" className="button" disabled={!!operation} onClick={saveBackup}>
          {t(backupId ? "archive.export" : "archive.recover")}
        </button>
      </div>
    </>}
  </section>;
}
