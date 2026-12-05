import { useEffect, useState } from "react";
import { MarkdownContent } from "./MarkdownContent";
import type { DesktopData, PullRequestView } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/markdown-panel.css";

const CHECK: Record<PullRequestView["checks"][number]["status"], StringKey> = {
  pending: "prCheckPending", "action-required": "prCheckAction", success: "prCheckPassed", failure: "prCheckFailed",
  skipped: "prCheckSkipped", neutral: "prCheckNeutral", cancelled: "prCheckCancelled",
};

/// The thread branch's pull request beside the chat (T3 PR view, read-only): state, checks and
/// comments. Reviewing and merging stay on GitHub.
export function PullRequestPanel({ data, threadId, onClose }: { data: DesktopData; threadId: string; onClose: () => void }) {
  const { t } = useLanguage();
  const [pr, setPr] = useState<PullRequestView | null | "error" | undefined>(undefined);
  const [revision, refresh] = useState(0);
  useEffect(() => {
    let live = true;
    setPr(undefined);
    data.threadPullRequest!(threadId).then(v => { if (live) setPr(v); }, () => { if (live) setPr("error"); });
    return () => { live = false; };
  }, [data, threadId, revision]);
  const open = (url: string | null) => { if (url) void data.openMarkdownLink(url).catch(() => undefined); };
  const failing = pr && pr !== "error" ? pr.checks.filter(c => c.status === "failure" || c.status === "action-required").length : 0;
  return <aside className="md-panel pr-panel" aria-label={t("prPanel")}>
    <header className="md-panel-head"><Icon name="link" /><b>{pr && pr !== "error" ? `#${pr.number} ${pr.title}` : t("prPanel")}</b>
      <span className="md-panel-tools">
        <button type="button" className="icon-button subtle" aria-label={t("gitRefresh")} title={t("gitRefresh")} onClick={() => refresh(n => n + 1)}><Icon name="sync" /></button>
        <button type="button" className="icon-button subtle" aria-label={t("prClose")} title={t("prClose")} onClick={onClose}><Icon name="close" /></button>
      </span></header>
    <div className="md-panel-body pr-body">
      {pr === undefined ? <p className="md-note" role="status">{t("loading")}</p>
        : pr === "error" ? <p className="md-note" role="alert">{t("prLoadError")}</p>
          : pr === null ? <p className="md-note">{t("prNone")}</p>
            : <>
              <p className="pr-meta">
                <span className="pr-state" data-state={pr.isDraft ? "draft" : pr.state}>{t(pr.isDraft ? "prDraft" : pr.state === "merged" ? "prMerged" : pr.state === "closed" ? "prClosed" : "prOpen")}</span>
                <span>{t("prBranches").replace("{head}", pr.headBranch).replace("{base}", pr.baseBranch)}</span>
                <span className="add">{`+${pr.additions}`}</span><span className="del">{`−${pr.deletions}`}</span>
                {pr.mergeability === "conflicting" && <span role="status">{t("prConflicts")}</span>}
              </p>
              {pr.url && <button type="button" className="changed-action" onClick={() => open(pr.url)}>{t("prOpenGithub")}</button>}
              <h3>{t("prChecks")}{pr.checks.length > 0 && <small>{failing ? t("prChecksFailing").replace("{n}", String(failing)) : ""}</small>}</h3>
              {pr.checks.length === 0 ? <p className="md-note">{t("prNoChecks")}</p> : <ul className="pr-checks">{pr.checks.map(c =>
                <li key={c.name} data-status={c.status}><span className="pr-dot" aria-hidden="true" />
                  {c.url ? <button type="button" className="text-button" onClick={() => open(c.url)}>{c.name}</button> : <span>{c.name}</span>}
                  <small>{t(CHECK[c.status])}{c.required ? ` · ${t("prRequired")}` : ""}</small></li>)}</ul>}
              {pr.body.trim() && <><h3>{t("prDescription")}</h3><div className="pr-text"><MarkdownContent source={pr.body} variant="chat" data={data} /></div></>}
              <h3>{t("prComments")}{pr.commentCount ? <small>{String(pr.commentCount)}</small> : null}</h3>
              {pr.comments.length === 0 ? <p className="md-note">{t("prNoComments")}</p> : <ol className="pr-comments">{pr.comments.map((c, i) =>
                <li key={i}><p className="pr-comment-head"><b>{c.author ?? t("prSomeone")}</b>{c.reviewState && <span>{c.reviewState.toLowerCase().replace(/_/g, " ")}</span>}{c.path && <code>{c.path}</code>}</p>
                  <div className="pr-text"><MarkdownContent source={c.body} variant="chat" data={data} /></div></li>)}</ol>}
            </>}
    </div>
  </aside>;
}
