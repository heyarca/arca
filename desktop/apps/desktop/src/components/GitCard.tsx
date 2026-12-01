import { useEffect, useRef, useState } from "react";
import type { ChatThread, DesktopData, GitAction, GitIssue, GitStatus } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

const issues = {
  busy: "gitBusy",
  updateRequired: "gitUpdateRequired",
  otherStaged: "gitOtherStaged",
  ghMissing: "gitGhMissing",
  credentials: "gitCredentials",
  nothing: "gitNothing",
  filesChanged: "gitFilesChanged",
  branchChanged: "gitBranchChanged",
  noRemote: "gitNoRemote",
  auth: "gitAuth",
  rejected: "gitRejected",
  message: "gitNeedMessage",
  title: "gitNeedTitle",
  failed: "gitFailed",
} satisfies Record<GitIssue, StringKey>;

export function GitCard({
  data,
  thread,
  standalone,
  turnBusy,
}: {
  data: DesktopData;
  thread: ChatThread;
  standalone: boolean;
  turnBusy: boolean;
}) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [readError, setReadError] = useState(false);
  const [reading, setReading] = useState(true);
  const [revision, refresh] = useState(0);
  const [busy, setBusy] = useState<GitAction["kind"] | null>(null);
  const [notice, setNotice] = useState<{ key: StringKey; sha?: string; error?: boolean; text?: string } | null>(null);
  // null = closed; otherwise the local branches read when the chip was opened.
  const [picker, setPicker] = useState<{ names: string[] | null; error: boolean } | null>(null);
  const [created, setCreated] = useState<{ branch: string; url: string } | null>(null);
  const [draft, setDraft] = useState<
    | { kind: "commit"; branch: string; message: string; featureBranch: boolean }
    | { kind: "pr"; branch: string; title: string; body: string }
    | null
  >(null);
  const inFlight = useRef(false);
  const reply = thread.messages.findLast((m) => m.role === "assistant");
  const summary = reply?.markdown.trim() || thread.title;
  const subject = (summary.split("\n").find((line) => line.trim()) || thread.title)
    .replace(/^[#*\s-]+|\*+$/g, "")
    .slice(0, 120);
  const updatedAt = turnBusy ? null : thread.updatedAt;
  const replyId = turnBusy ? null : reply?.id;
  useEffect(() => {
    if (turnBusy) return;
    const controller = new AbortController();
    setReading(true);
    data.threadGit?.(thread.id, controller.signal).then(
      (value) => {
        if (!controller.signal.aborted) {
          setStatus(value);
          setReadError(false);
          setReading(false);
        }
      },
      () => {
        if (!controller.signal.aborted) {
          setReadError(true);
          setReading(false);
        }
      },
    );
    return () => controller.abort();
  }, [data, thread.id, turnBusy, updatedAt, replyId, revision]);
  const toggleBranches = () => {
    if (picker) return setPicker(null);
    setPicker({ names: null, error: false });
    data.threadBranches?.(thread.id).then(
      (value) => setPicker((p) => p && { names: value.branches, error: false }),
      () => setPicker((p) => p && { names: null, error: true }),
    );
  };
  const open = async (url: string) => {
    try {
      await data.openMarkdownLink(url);
    } catch {
      setNotice({ key: "gitBrowserError", error: true });
    }
  };
  const run = async (action: GitAction) => {
    if (turnBusy || inFlight.current || !data.runGit || reading || readError) return;
    if (action.kind === "createPr" && !status?.prText) return;
    inFlight.current = true;
    setBusy(action.kind);
    setNotice(null);
    try {
      const result = await data.runGit(thread.id, action);
      if ("error" in result) {
        setNotice({ key: issues[result.error] ?? "gitFailed", error: true, text: result.message });
      } else {
        setDraft(null);
        setPicker(null);
        if (result.kind === "pulled") setNotice({ key: result.upToDate ? "gitUpToDate" : "gitPulled" });
        if (result.kind === "switched") setNotice({ key: "gitSwitched" });
        if (result.kind === "committed") setNotice({ key: "gitCommitted", sha: result.sha.slice(0, 8) });
        if (result.kind === "pushed") setNotice({ key: "gitPushed" });
        if (result.kind === "pr") {
          if (result.status === "opened_existing") setNotice({ key: "gitExistingPr" });
          if (result.url) {
            setCreated({ branch: action.branch, url: result.url });
            await open(result.url);
          } else if (result.status === "created") setNotice({ key: "gitPrCreated" });
        }
      }
    } catch {
      setNotice({ key: "gitFailed", error: true });
    } finally {
      inFlight.current = false;
      setBusy(null);
      setReading(true);
      refresh((n) => n + 1);
    }
  };
  const branch = status?.branch;
  const changes = new Set(thread.changes?.map((f) => f.path));
  // With an unreadable checkpoint the thread's own list is incomplete; offer every changed file.
  const files = status?.files.filter((p) => thread.missingChanges || changes.has(p)) ?? [];
  const pr = status?.pr || (created && created.branch === branch ? created.url : null);
  if (!status && !readError) return null;
  const disabled = turnBusy || !!busy || reading || readError;
  const full = (key: StringKey, n: number) => t(key).replace("{n}", String(n));
  const pushOff = disabled || !status?.remote || (!!status.upstream && status.ahead === 0);
  const pullOff = disabled || !status?.remote || !status.upstream;
  // One primary at a time: catching up beats publishing.
  const primary = status && status.behind > 0 && !pullOff ? "pull" : status && status.ahead > 0 && !pushOff ? "push" : null;
  const content = (
    <>
      {readError && (
        <p role="alert">
          {t("gitReadError")}{" "}
          <button className="changed-action" onClick={() => refresh((n) => n + 1)}>
            {t("gitRefresh")}
          </button>
        </p>
      )}
      {status && (
        <div className="git-meta">
          {branch && data.threadBranches ? (
            <button
              type="button"
              className="git-branch"
              aria-label={t("gitSwitchBranch")}
              aria-expanded={!!picker}
              disabled={disabled}
              onClick={toggleBranches}
            >
              {branch}
            </button>
          ) : (
            <b>{branch || t("gitDetached")}</b>
          )}
          {status.head && <code>{status.head}</code>}
          {status.upstream ? (
            <>
              {status.ahead > 0 && (
                <span className="git-chip" role="img" aria-label={full("gitAheadFull", status.ahead)} title={full("gitAheadFull", status.ahead)}>
                  {full("gitAheadChip", status.ahead)}
                </span>
              )}
              {status.behind > 0 && (
                <span className="git-chip" role="img" aria-label={full("gitBehindFull", status.behind)} title={full("gitBehindFull", status.behind)}>
                  {full("gitBehindChip", status.behind)}
                </span>
              )}
            </>
          ) : (
            <span>{t(status.remote ? "gitUnpublished" : "gitNoRemote")}</span>
          )}
        </div>
      )}
      {picker && branch && (
        <ul className="git-branches" aria-label={t("gitBranchList")}>
          {picker.error && <li role="alert">{t("gitBranchesError")}</li>}
          {!picker.error && !picker.names && <li>{t("gitLoadingBranches")}</li>}
          {picker.names?.map((name) => (
            <li key={name}>
              <button
                type="button"
                className="changed-action"
                aria-current={name === branch || undefined}
                disabled={disabled || name === branch}
                onClick={() => void run({ kind: "switchBranch", branch, name })}
              >
                {name}
              </button>
            </li>
          ))}
        </ul>
      )}
      {branch && status && (
        <div className="git-buttons">
          <button
            type="button"
            className="changed-action"
            data-command="commit"
            disabled={disabled || !files.length}
            onClick={() => {
              setDraft({
                kind: "commit",
                branch,
                message: subject,
                featureBranch: status.isDefault && !thread.worktreePath,
              });
              setNotice(null);
            }}
          >
            {t("gitCommit")}
          </button>
          <button
            type="button"
            className={primary === "push" ? "changed-action primary" : "changed-action"}
            disabled={pushOff}
            onClick={() => {
              void run({ kind: "push", branch });
            }}
          >
            {t(busy === "push" ? "gitPushing" : "gitPush")}
          </button>
          <button
            type="button"
            className={primary === "pull" ? "changed-action primary" : "changed-action"}
            disabled={pullOff}
            onClick={() => {
              void run({ kind: "pull", branch });
            }}
          >
            {t(busy === "pull" ? "gitPulling" : "gitPull")}
          </button>
          {pr ? (
            <a
              href={pr}
              onClick={(e) => {
                e.preventDefault();
                void open(pr);
              }}
            >
              {t("gitOpenPr")}
            </a>
          ) : (
            <button
              type="button"
              className="changed-action"
              disabled={
                disabled || !status.prText || !status.remote || status.isDefault || !status.upstream || status.ahead > 0
              }
              onClick={() => {
                setDraft({ kind: "pr", branch, title: subject, body: summary.slice(0, 60000) });
                setNotice(null);
              }}
            >
              {t("gitCreatePr")}
            </button>
          )}
        </div>
      )}
      {branch && status && !status.prText && !pr && <p>{t("gitUpdateRequired")}</p>}
      {draft && branch && status && (draft.kind === "commit" || status.prText) && (
        <form
          className="git-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (draft.branch !== branch) return;
            void run(
              draft.kind === "commit"
                ? {
                    kind: "commit",
                    branch,
                    message: draft.message,
                    files,
                    featureBranch: draft.featureBranch,
                  }
                : { kind: "createPr", branch, title: draft.title, body: draft.body },
            );
          }}
        >
          {draft.kind === "commit" ? (
            <>
              <label>
                {t("gitMessage")}
                <input
                  autoFocus
                  value={draft.message}
                  maxLength={10000}
                  onChange={(e) => setDraft({ ...draft, message: e.target.value })}
                />
              </label>
              {status.isDefault && !thread.worktreePath && (
                <label className="git-checkbox">
                  <input
                    type="checkbox"
                    checked={draft.featureBranch}
                    onChange={(e) => setDraft({ ...draft, featureBranch: e.target.checked })}
                  />
                  {t("gitFeatureBranch")}
                </label>
              )}
              <small>{t("gitCommitCount").replace("{count}", String(files.length))}</small>
            </>
          ) : (
            <>
              <label>
                {t("gitPrTitle")}
                <input
                  autoFocus
                  maxLength={256}
                  value={draft.title}
                  onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                />
              </label>
              <label>
                {t("gitPrBody")}
                <textarea
                  rows={3}
                  maxLength={60000}
                  value={draft.body}
                  onChange={(e) => setDraft({ ...draft, body: e.target.value })}
                />
              </label>
            </>
          )}
          {draft.branch !== branch && <p role="alert">{t("gitBranchChanged")}</p>}
          <div className="git-buttons">
            <button
              className="changed-action git-primary"
              type="submit"
              disabled={
                disabled || draft.branch !== branch ||
                (draft.kind === "commit" ? !draft.message.trim() || !files.length : !draft.title.trim())
              }
            >
              {t(
                draft.kind === "commit"
                  ? busy
                    ? "gitCommitting"
                    : "gitSaveCommit"
                  : busy
                    ? "gitCreating"
                    : "gitSubmitPr",
              )}
            </button>
            <button className="changed-action" type="button" disabled={!!busy} onClick={() => setDraft(null)}>
              {t("gitCancel")}
            </button>
          </div>
        </form>
      )}
      {notice?.key === "gitPrCreated" && (
        <button type="button" className="changed-action" onClick={() => refresh((n) => n + 1)}>
          {t("gitRefresh")}
        </button>
      )}
      {notice && (!reading || notice.error) && (
        <p className="changed-note" role={notice.error ? "alert" : "status"}>
          {notice.text ? <span className="git-engine-text">{notice.text}</span> : t(notice.key)}{" "}
          {notice.sha && <code>{notice.sha}</code>}
        </p>
      )}
    </>
  );
  return standalone ? (
    <section className="changed-files git-card" aria-label={t("gitRepository")}>
      {content}
    </section>
  ) : (
    <div className="git-card">{content}</div>
  );
}
