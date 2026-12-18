import { useEffect, useRef, useState } from "react";
import type { ChatThread, DesktopData, GitAction, GitIssue, GitStatus } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { SearchField } from "./SearchField";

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
  branchName: "gitBranchNameInvalid",
  branchExists: "gitBranchExists",
  hasRemote: "gitHasRemote",
  repositoryName: "gitRepositoryName",
  failed: "gitFailed",
} satisfies Record<GitIssue, StringKey>;

export function GitCard({
  data,
  thread,
  standalone,
  turnBusy,
  onShowPr,
}: {
  data: DesktopData;
  thread: ChatThread;
  standalone: boolean;
  turnBusy: boolean;
  /** Opens the branch's pull request (checks, comments) beside the chat. */
  onShowPr?: () => void;
}) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [readError, setReadError] = useState(false);
  const [reading, setReading] = useState(true);
  const [revision, refresh] = useState(0);
  const [busy, setBusy] = useState<GitAction["kind"] | null>(null);
  const [notice, setNotice] = useState<{ key: StringKey; sha?: string; error?: boolean; text?: string } | null>(null);
  // null = closed; otherwise the branches read when the chip was opened.
  const [picker, setPicker] = useState<{ names: string[] | null; remotes: string[]; error: boolean } | null>(null);
  const [filter, setFilter] = useState("");
  const [created, setCreated] = useState<{ branch: string; url: string } | null>(null);
  const [draft, setDraft] = useState<
    | { kind: "commit"; branch: string; message: string; featureBranch: boolean; skipped: string[]; then: "commit" | "push" | "pr" }
    | { kind: "pr"; branch: string; title: string; body: string }
    | { kind: "publish"; branch: string; repository: string; public: boolean }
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
  // Between turns the engine pushes changes made outside Arca (an editor, a terminal) as they happen.
  useEffect(() => {
    if (turnBusy || !data.watchThreadGit) return;
    return data.watchThreadGit(thread.id, (value) => {
      if (inFlight.current) return;
      setStatus(value);
      setReadError(false);
    });
  }, [data, thread.id, turnBusy]);
  const toggleBranches = () => {
    if (picker) return setPicker(null);
    setPicker({ names: null, remotes: [], error: false });
    setFilter("");
    data.threadBranches?.(thread.id).then(
      (value) => setPicker((p) => p && { names: value.branches, remotes: value.remotes ?? [], error: false }),
      () => setPicker((p) => p && { names: null, remotes: [], error: true }),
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
        if (result.kind === "committed") {
          setNotice({ key: result.pr ? "gitCommittedPr" : result.pushed ? "gitCommittedPushed" : "gitCommitted", sha: result.sha.slice(0, 8) });
          if (result.pr) {
            setCreated({ branch: result.branch ?? action.branch, url: result.pr });
            await open(result.pr);
          }
        }
        if (result.kind === "pushed") setNotice({ key: "gitPushed" });
        if (result.kind === "published") {
          setNotice({ key: "gitPublished" });
          if (result.url) await open(result.url);
        }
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
  const picked = draft?.kind === "commit" ? files.filter((f) => !draft.skipped.includes(f)) : files;
  const needle = filter.trim().toLowerCase();
  const match = (name: string) => name.toLowerCase().includes(needle);
  const newBranch = filter.trim();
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
        <div className="git-picker">
          <form
            className="git-branch-search"
            onSubmit={(e) => {
              e.preventDefault();
              if (newBranch && !picker.names?.includes(newBranch)) void run({ kind: "createBranch", branch, name: newBranch });
            }}
          >
            <SearchField
              compact
              autoFocus
              aria-label={t("gitBranchSearch")}
              placeholder={t("gitBranchSearch")}
              value={filter}
              maxLength={200}
              spellCheck={false}
              onChange={(e) => setFilter(e.target.value)}
            />
            {newBranch && picker.names && !picker.names.includes(newBranch) && (
              <button type="submit" className="changed-action" disabled={disabled}>
                {t("gitCreateBranch").replace("{name}", newBranch)}
              </button>
            )}
          </form>
          <ul className="git-branches" aria-label={t("gitBranchList")}>
            {picker.error && <li role="alert">{t("gitBranchesError")}</li>}
            {!picker.error && !picker.names && <li>{t("gitLoadingBranches")}</li>}
            {picker.names?.filter(match).map((name) => (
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
          {picker.remotes.some(match) && (
            <ul className="git-branches" aria-label={t("gitRemoteBranches")}>
              {picker.remotes.filter(match).map((name) => (
                <li key={name}>
                  <button
                    type="button"
                    className="changed-action git-remote"
                    disabled={disabled}
                    onClick={() => void run({ kind: "switchBranch", branch, name })}
                  >
                    {name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {branch && status && (
        <div className="git-buttons">
          {!status.remote && (
            <button
              type="button"
              className="changed-action"
              disabled={disabled}
              onClick={() => {
                const folder = (thread.worktreePath ?? "").split("/").filter(Boolean).at(-1) ?? "";
                setDraft({ kind: "publish", branch, repository: folder.replace(/[^A-Za-z0-9._-]+/g, "-"), public: false });
                setNotice(null);
              }}
            >
              {t("gitPublish")}
            </button>
          )}
          <button
            type="button"
            className="changed-action"
            data-command="commit"
            disabled={disabled || !files.length}
            onClick={() => {
              setDraft({
                kind: "commit",
                branch,
                message: "",
                featureBranch: status.isDefault && !thread.worktreePath,
                skipped: [],
                then: "commit",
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
          ) : null}
          {pr && onShowPr && data.threadPullRequest ? (
            <button type="button" className="changed-action" onClick={onShowPr}>
              {t("gitPrDetails")}
            </button>
          ) : null}
          {pr ? null : (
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
      {draft?.kind === "publish" && branch && status && (
        <form
          className="git-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (draft.branch === branch && draft.repository.trim())
              void run({ kind: "publish", branch, repository: draft.repository.trim(), public: draft.public });
          }}
        >
          <label>
            {t("gitRepositoryNameLabel")}
            <input autoFocus maxLength={201} spellCheck={false} value={draft.repository} placeholder={t("gitRepositoryPlaceholder")}
              onChange={(e) => setDraft({ ...draft, repository: e.target.value })} />
          </label>
          <span role="radiogroup" aria-label={t("gitVisibility")} className="git-then">
            {([false, true] as const).map((pub) => (
              <button key={String(pub)} type="button" role="radio" aria-checked={draft.public === pub}
                onClick={() => setDraft({ ...draft, public: pub })}>{t(pub ? "gitPublic" : "gitPrivate")}</button>
            ))}
          </span>
          <small>{t("gitPublishNote")}</small>
          <div className="git-buttons">
            <button className="changed-action git-primary" type="submit" disabled={disabled || !draft.repository.trim() || draft.branch !== branch}>
              {t(busy === "publish" ? "gitPublishing" : "gitPublishSubmit")}
            </button>
            <button className="changed-action" type="button" disabled={!!busy} onClick={() => setDraft(null)}>{t("gitCancel")}</button>
          </div>
        </form>
      )}
      {draft && draft.kind !== "publish" && branch && status && (draft.kind === "commit" || status.prText) && (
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
                    files: picked,
                    featureBranch: draft.featureBranch,
                    ...(draft.then === "commit" ? {} : { then: draft.then }),
                  }
                : { kind: "createPr", branch, title: draft.title, body: draft.body },
            );
          }}
        >
          {draft.kind === "commit" ? (
            <>
              <label>
                {t("gitMessage")}
                <textarea
                  autoFocus
                  rows={2}
                  value={draft.message}
                  maxLength={10000}
                  placeholder={t("gitMessageAuto")}
                  onChange={(e) => setDraft({ ...draft, message: e.target.value })}
                />
              </label>
              {files.length > 1 && (
                <fieldset className="git-files">
                  <legend>{t("gitCommitFiles")}</legend>
                  {files.map((f) => (
                    <label key={f} className="git-checkbox">
                      <input
                        type="checkbox"
                        checked={!draft.skipped.includes(f)}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            skipped: e.target.checked ? draft.skipped.filter((x) => x !== f) : [...draft.skipped, f],
                          })
                        }
                      />
                      <code>{f}</code>
                    </label>
                  ))}
                </fieldset>
              )}
              {status.isDefault && !thread.worktreePath && (
                <label className="git-checkbox">
                  <input
                    type="checkbox"
                    checked={draft.featureBranch}
                    onChange={(e) =>
                      setDraft({ ...draft, featureBranch: e.target.checked, then: !e.target.checked && draft.then === "pr" ? "push" : draft.then })
                    }
                  />
                  {t("gitFeatureBranch")}
                </label>
              )}
              <small>{t("gitCommitCount").replace("{count}", String(picked.length))}</small>
              {status.remote && (
                <span role="radiogroup" aria-label={t("gitAfterCommit")} className="git-then">
                  {(["commit", "push", "pr"] as const).map((then) => (
                    <button
                      key={then}
                      type="button"
                      role="radio"
                      aria-checked={draft.then === then}
                      disabled={then === "pr" && status.isDefault && !draft.featureBranch}
                      onClick={() => setDraft({ ...draft, then })}
                    >
                      {t(then === "commit" ? "gitThenCommit" : then === "push" ? "gitThenPush" : "gitThenPr")}
                    </button>
                  ))}
                </span>
              )}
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
                (draft.kind === "commit" ? !picked.length : !draft.title.trim())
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
