import { useEffect, useRef, useState } from "react";
import type { ChatThread, DesktopData, GitAction, GitIssue, GitStatus } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

const issues = {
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
}: {
  data: DesktopData;
  thread: ChatThread;
  standalone: boolean;
}) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [readError, setReadError] = useState(false);
  const [reading, setReading] = useState(true);
  const [revision, refresh] = useState(0);
  const [busy, setBusy] = useState<GitAction["kind"] | null>(null);
  const [notice, setNotice] = useState<{ key: StringKey; sha?: string; error?: boolean } | null>(null);
  const [created, setCreated] = useState<{ branch: string; url: string } | null>(null);
  const [draft, setDraft] = useState<
    | { kind: "commit"; message: string; featureBranch: boolean }
    | { kind: "pr"; title: string; body: string }
    | null
  >(null);
  const inFlight = useRef(false);
  const reply = thread.messages.findLast((m) => m.role === "assistant");
  const summary = reply?.markdown.trim() || thread.title;
  const subject = (summary.split("\n").find((line) => line.trim()) || thread.title)
    .replace(/^[#*\s-]+|\*+$/g, "")
    .slice(0, 120);
  useEffect(() => {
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
  }, [data, thread.id, thread.updatedAt, reply?.id, revision]);
  useEffect(() => {
    setDraft(null);
    setNotice(null);
    setCreated(null);
  }, [thread.id, reply?.id]);
  const open = async (url: string) => {
    try {
      await data.openMarkdownLink(url);
    } catch {
      setNotice({ key: "gitBrowserError", error: true });
    }
  };
  const run = async (action: GitAction) => {
    if (inFlight.current || !data.runGit || reading || readError) return;
    inFlight.current = true;
    setBusy(action.kind);
    setNotice(null);
    try {
      const result = await data.runGit(thread.id, action);
      if ("error" in result) setNotice({ key: issues[result.error] ?? "gitFailed", error: true });
      else {
        setDraft(null);
        if (result.kind === "committed") setNotice({ key: "gitCommitted", sha: result.sha.slice(0, 8) });
        if (result.kind === "pushed") setNotice({ key: "gitPushed" });
        if (result.kind === "pr") {
          if (result.url) {
            setCreated({ branch: action.branch, url: result.url });
            await open(result.url);
          } else setNotice({ key: "gitPrCreated" });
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
  useEffect(() => {
    setDraft(null);
  }, [branch]);
  const changes = new Set(thread.changes?.map((f) => f.path));
  const files = status?.files.filter((p) => changes.has(p)) ?? [];
  const pr = status?.pr || (created && created.branch === branch ? created.url : null);
  if (!status && !readError) return null;
  const disabled = !!busy || reading || readError;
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
          <b>{branch || t("gitDetached")}</b>
          {status.head && <code>{status.head}</code>}
          {status.upstream ? (
            <span>
              {t("gitCounts")
                .replace("{ahead}", String(status.ahead))
                .replace("{behind}", String(status.behind))}
            </span>
          ) : (
            <span>{t(status.remote ? "gitUnpublished" : "gitNoRemote")}</span>
          )}
        </div>
      )}
      {branch && status && (
        <div className="git-buttons">
          <button
            type="button"
            className="changed-action"
            disabled={disabled || !files.length}
            onClick={() => {
              setDraft({
                kind: "commit",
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
            className="changed-action"
            disabled={disabled || !status.remote || (status.upstream && status.ahead === 0)}
            onClick={() => {
              void run({ kind: "push", branch });
            }}
          >
            {t(busy === "push" ? "gitPushing" : "gitPush")}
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
                disabled || !status.remote || status.isDefault || !status.upstream || status.ahead > 0
              }
              onClick={() => {
                setDraft({ kind: "pr", title: subject, body: summary.slice(0, 60000) });
                setNotice(null);
              }}
            >
              {t("gitCreatePr")}
            </button>
          )}
        </div>
      )}
      {draft && branch && status && (
        <form
          className="git-form"
          onSubmit={(e) => {
            e.preventDefault();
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
          <div className="git-buttons">
            <button
              className="changed-action git-primary"
              type="submit"
              disabled={
                disabled ||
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
      {notice && (
        <p className="changed-note" role={notice.error ? "alert" : "status"}>
          {t(notice.key)} {notice.sha && <code>{notice.sha}</code>}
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
