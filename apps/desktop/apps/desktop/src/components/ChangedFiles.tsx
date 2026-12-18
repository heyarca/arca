import { useState } from "react";
import type { ChatThread, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { CheckpointPanel } from "./CheckpointPanel";
import { GitCard } from "./GitCard";
import { Icon } from "./Icon";

/// What the agent changed in this thread: files with +/- counts, the patch on demand, and the
/// folder in an editor or Finder.
export function ChangedFiles({ data, thread, folder, onOpenFile, onViewDiff, onShowPr, diffOpen = false, streaming = false }: { data: DesktopData; thread: ChatThread; streaming?: boolean; onViewDiff?: () => void; onShowPr?: () => void; diffOpen?: boolean; folder: string | null; onOpenFile?: (path: string) => void }) {
  const { t } = useLanguage();
  const [legacyOpen, setLegacyOpen] = useState(false);
  const expanded = data.turnDiff ? diffOpen : legacyOpen;
  const view = data.turnDiff ? onViewDiff : () => setLegacyOpen(value => !value);
  const [error, setError] = useState(false);
  const files = thread.changes ?? [];
  const git = folder && data.threadGit && data.runGit && (files.length > 0 || thread.messages.some((m) => m.role === "assistant"))
    ? <GitCard key={thread.id} data={data} thread={thread} turnBusy={streaming || thread.status === "running" || thread.status === "starting"} standalone={!files.length && !thread.missingChanges} onShowPr={onShowPr} /> : null;
  // Only a confirmed empty change list hides the card. A checkpoint the engine could not read means
  // files may have changed, so the card says so instead of going quiet.
  // No folder means a plain chat (the engine's scratch folder): nothing there to review or undo.
  const unreadable = Boolean(thread.missingChanges) && !streaming;
  const showFiles = Boolean(folder) && (files.length > 0 || unreadable || Boolean(thread.checkpointTurns?.length));
  const add = files.reduce((n, f) => n + f.additions, 0);
  const del = files.reduce((n, f) => n + f.deletions, 0);
  if (!showFiles && !git) return null;
  return (
    <div className={showFiles ? "changed-files" : undefined} role={showFiles ? "region" : undefined} aria-label={showFiles ? t("changedFiles") : undefined}>
      {showFiles && <>
      <div className="changed-head">
        <Icon name="edit" />
        <b>{t("changedFiles")}</b>
        {files.length > 0 && <><span className="changed-count">{t("changedFilesCount").replace("{count}", String(files.length))}</span>
        <span className="add">{`+${add}`}</span><span className="del">{`−${del}`}</span></>}
        <span className="changed-actions">
          {data.threadDiff && view && <button type="button" className="changed-action" data-command="diff" aria-expanded={expanded} onClick={view}>{t(expanded ? "hideDiff" : "viewDiff")}</button>}
          {data.openInEditor && <button type="button" className="changed-action" onClick={() => { setError(false); data.openInEditor!(thread.id).catch(() => setError(true)); }}>{t("openInEditor")}</button>}
          {data.revealInFinder && <button type="button" className="changed-action" onClick={() => { setError(false); void data.revealInFinder!(thread.id).catch(() => setError(true)); }}>{t("revealInFinder")}</button>}
        </span>
      </div>
      <ul className="changed-list">{files.map((f) => <li key={f.path}>{onOpenFile && (data.readWorkspaceFile || /\.(md|markdown)$/i.test(f.path))
        ? <button type="button" className="changed-file-open" onClick={() => onOpenFile(folder && !f.path.startsWith("/") ? `${folder}/${f.path}` : f.path)}><code>{f.path}</code></button>
        : <code>{f.path}</code>}<span className="add">{`+${f.additions}`}</span><span className="del">{`−${f.deletions}`}</span></li>)}</ul>
      {unreadable && <p className="changed-note" role="status">{t(files.length ? "diffIncomplete" : "changesUnreadable")}</p>}
      {legacyOpen && !data.turnDiff && <CheckpointPanel data={data} thread={thread} initialRun={null} onClose={() => setLegacyOpen(false)} />}
      {error && <p className="changed-note" role="alert">{t("editorError")}</p>}
      </>}
      {git}
    </div>
  );
}
