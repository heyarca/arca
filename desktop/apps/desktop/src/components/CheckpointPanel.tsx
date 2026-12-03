import { useEffect, useMemo, useState } from "react";
import type { BranchCommit, ChatDiff, ChatThread, DesktopData, ReviewDiff } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { parsePatch } from "./checkpointPatch";
import type { FilePatch } from "./checkpointPatch";
import "../styles/markdown-panel.css";
import "../styles/checkpoint-panel.css";

type Tree = { directories: Map<string, Tree>; files: FilePatch[] };
function fileTree(files: FilePatch[]) {
  const root: Tree = { directories: new Map(), files: [] };
  for (const file of files) {
    let branch = root;
    for (const name of file.path.split("/").slice(0, -1)) {
      let child = branch.directories.get(name);
      if (!child) { child = { directories: new Map(), files: [] }; branch.directories.set(name, child); }
      branch = child;
    }
    branch.files.push(file);
  }
  return root;
}

function Branch({ tree, selected, select }: { tree: Tree; selected: string; select: (path: string) => void }) {
  return <ul>{Array.from(tree.directories, ([name, child]) => <li key={name}><details open><summary>{`${name}/`}</summary>
    <Branch tree={child} selected={selected} select={select} /></details></li>)}
    {tree.files.map(file => <li key={file.path}><button aria-current={file.path === selected ? "true" : undefined} onClick={() => select(file.path)}>
      <span>{file.path.split("/").at(-1)}</span><small>{`+${file.additions} −${file.deletions}`}</small></button></li>)}</ul>;
}

function PatchBody({ file, copy, open }: { file: FilePatch; copy: (text: string) => Promise<void>; open?: (path: string) => void }) {
  const { t } = useLanguage();
  const [largeOpen, expand] = useState(false);
  const [copied, setCopied] = useState<"copied" | "clipboardUnavailable" | null>(null);
  const [engine, setEngine] = useState<typeof import("highlight.js").default | null>(null);
  const large = file.lines.length > 300 || file.lines.some(l => l.text.length > 4000);
  const visible = !large || largeOpen;
  useEffect(() => {
    if (visible) void import("highlight.js/lib/common").then(m => setEngine(m.default), () => {});
  }, [visible]);
  const code = useMemo(() => {
    if (!visible) return null;
    const lang = file.path.split(".").at(-1)?.toLowerCase();
    return file.lines.map(({ text, old, next }, i) => {
      const source = old !== undefined || next !== undefined;
      const html = source && engine && lang && engine.getLanguage(lang) && text.length < 4000
        ? engine.highlight(text.slice(1), { language: lang }).value : null;
      return <div key={i} className="checkpoint-line" data-kind={source ? text[0] : "meta"}>
        <small>{old}</small><small>{next}</small>
        {html === null ? <code>{text}</code> : <code>{text[0]}<span dangerouslySetInnerHTML={{ __html: html }} /></code>}
      </div>;
    });
  }, [engine, file, visible]);
  const firstLine = file.lines.find(l => l.next !== undefined)?.next;
  return <section className="checkpoint-file"><header><b>{file.path}</b><span className="checkpoint-file-actions">
    {open && <button className="changed-action" onClick={() => open(firstLine ? `${file.path}#L${firstLine}` : file.path)}>{t("diffOpenFile")}</button>}
    <button className="changed-action" onClick={async () => {
    try { await copy(file.path); setCopied("copied"); } catch { setCopied("clipboardUnavailable"); }
  }}>{t("diffCopyPath")}</button></span></header>{copied && <small role="status">{t(copied)}</small>}
    {large && <button className="changed-action" aria-expanded={largeOpen} onClick={() => expand(!largeOpen)}>{t(largeOpen ? "hideDiff" : "diffExpand")}</button>}
    {visible && <div className="checkpoint-code">{code}</div>}
  </section>;
}

function Contents({ patch, fallback, copy, open }: { patch: ChatDiff; fallback: string; copy: (path: string) => Promise<void>; open?: (path: string) => void }) {
  const { t } = useLanguage();
  const { files, truncated } = useMemo(() => parsePatch(patch, fallback), [patch, fallback]);
  const [path, select] = useState("");
  const tree = useMemo(() => fileTree(files), [files]);
  const file = files.find(f => f.path === path) ?? files[0];
  return <div className="checkpoint-body">{truncated && <p role="status">{t("diffTruncated")}</p>}{file ? <>
    <nav aria-label={t("changedFiles")} className="checkpoint-tree"><Branch tree={tree} selected={file.path} select={select} /></nav>
    <PatchBody key={file.path} file={file} copy={copy} open={open} />
  </> : <p className="md-note">{t("diffEmpty")}</p>}</div>;
}

/** Where a diff comes from: the agent's turns, or the checkout itself (T3's diff source picker). */
type Scope = "turn" | "thread" | "working-tree" | "branch-range" | "commits";

export function CheckpointPanel({ data, thread, initialRun, onClose, onOpenFile }: {
  data: DesktopData; thread: ChatThread; initialRun: string | null; onClose: () => void;
  /** Opens a changed file in the viewer (`path#L<n>` at its first changed line). */
  onOpenFile?: (path: string) => void;
}) {
  const { t } = useLanguage();
  const turns = thread.checkpointTurns ?? [];
  const latest = turns.at(-1)?.runId;
  const [scope, setScope] = useState<Scope>(initialRun ? "turn" : "thread");
  const [chosen, choose] = useState(initialRun);
  const run = scope === "turn" ? (turns.find(item => item.runId === chosen)?.runId ?? latest) : undefined;
  const [commits, setCommits] = useState<{ list: BranchCommit[]; truncated: boolean } | "error" | null>(null);
  const [sha, setSha] = useState<string | null>(null);
  const commit = scope === "commits" && commits && commits !== "error" ? (commits.list.find(c => c.sha === sha) ?? commits.list[0]) : undefined;
  const [result, setResult] = useState<ChatDiff | ReviewDiff | "error" | null>(null);
  useEffect(() => {
    if (scope !== "commits" || commits || !data.branchCommits) return;
    let current = true;
    data.branchCommits(thread.id).then(v => { if (current) setCommits({ list: v.commits, truncated: v.truncated }); },
      () => { if (current) setCommits("error"); });
    return () => { current = false; };
  }, [data, thread.id, scope, commits]);
  useEffect(() => {
    let current = true;
    setResult(null);
    const review = data.reviewDiff;
    const promise = scope === "working-tree" || scope === "branch-range" ? review?.(thread.id, { kind: scope })
      : scope === "commits" ? (commits === "error" ? Promise.reject(new Error("commits"))
        : commit && review ? review(thread.id, { kind: "commit", sha: commit.sha })
          : commits ? Promise.resolve({ diff: "", repositories: [] }) : null)
        : run && data.turnDiff ? data.turnDiff(thread.id, run) : data.threadDiff?.(thread.id);
    promise?.then(d => { if (current) setResult(d); }, () => { if (current) setResult("error"); });
    return () => { current = false; };
  }, [data, thread.id, thread.updatedAt, latest, run, scope, commit, commits]);
  const source = (key: Scope, label: Parameters<typeof t>[0], disabled = false) =>
    <button aria-pressed={scope === key} disabled={disabled} onClick={() => setScope(key)}>{t(label)}</button>;
  const title = result && result !== "error" && "title" in result && scope !== "working-tree" ? result.title : null;
  return <aside className="md-panel checkpoint-panel" aria-label={t("viewDiff")}>
    <header className="md-panel-head"><Icon name="edit" /><b>{t("changedFiles")}</b>
      <button className="icon-button subtle" onClick={onClose} aria-label={t("diffClose")}><Icon name="close" /></button></header>
    <div className="checkpoint-controls" role="group" aria-label={t("diffSource")}>
      {source("turn", "diffThisTurn", !latest || !data.turnDiff)}
      {source("thread", "diffWholeThread")}
      {data.reviewDiff && <>
        {source("working-tree", "diffUncommitted")}
        {source("branch-range", "diffBranch")}
        {data.branchCommits && source("commits", "diffCommits")}
      </>}
      {run && <select aria-label={t("diffThisTurn")} value={run} onChange={e => choose(e.target.value)}>
        {turns.map(turn => <option key={turn.runId} value={turn.runId}>{t("diffTurn").replace("{n}", String(turn.ordinal))}</option>)}</select>}
      {commit && commits && commits !== "error" && <select aria-label={t("diffCommits")} value={commit.sha} onChange={e => setSha(e.target.value)}>
        {commits.list.map(c => <option key={c.sha} value={c.sha}>{`${c.sha.slice(0, 7)} ${c.subject}`}</option>)}</select>}
    </div>
    {title && <p className="checkpoint-source-title" title={title}>{title}</p>}
    {result === "error" ? <p role="alert" className="md-note">{t("diffError")}</p> : result === null
      ? <p role="status" className="md-note">{t("diffLoading")}</p>
      : scope === "commits" && commits && commits !== "error" && !commits.list.length ? <p className="md-note">{t("diffNoCommits")}</p>
        : <Contents copy={data.copyMarkdownCode} patch={result} fallback={thread.changes?.[0]?.path ?? t("changes")}
          open={onOpenFile && scope !== "commits" ? onOpenFile : undefined} />}
  </aside>;
}
