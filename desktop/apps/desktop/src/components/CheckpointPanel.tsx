import { useEffect, useMemo, useRef, useState } from "react";
import type { BranchCommit, ChatDiff, ChatThread, DesktopData, ReviewDiff, ReviewSource } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { SearchField } from "./SearchField";
import { parsePatch } from "./checkpointPatch";
import { Select, SelectItem } from "./Select";
import type { FilePatch, PatchLine } from "./checkpointPatch";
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

type Layout = "unified" | "split";
type Hljs = typeof import("highlight.js").default;
const LAYOUT_KEY = "arca.diff.layout";
const readLayout = (): Layout => { try { return localStorage.getItem(LAYOUT_KEY) === "split" ? "split" : "unified"; } catch { return "unified"; } };

/** A diff line's code: syntax colors when the language is known, plain otherwise. */
function Code({ text, lang, engine }: { text: string; lang?: string; engine: Hljs | null }) {
  const html = engine && lang && engine.getLanguage(lang) && text.length < 4000 ? engine.highlight(text, { language: lang, ignoreIllegals: true }).value : null;
  return html === null ? <>{text}</> : <span dangerouslySetInnerHTML={{ __html: html }} />;
}

/** Side-by-side rows: context on both sides, each run of removals paired with the additions after it. */
export function splitRows(lines: PatchLine[]) {
  type Side = { n?: number; text: string; kind: "-" | "+" | " " } | null;
  const rows: { left: Side; right: Side; meta?: string; line: PatchLine }[] = [];
  let dels: PatchLine[] = [], adds: PatchLine[] = [];
  const flush = () => {
    for (let i = 0; i < Math.max(dels.length, adds.length); i++) {
      const d = dels[i], a = adds[i];
      rows.push({ line: (a ?? d)!, left: d ? { n: d.old, text: d.text.slice(1), kind: "-" } : null, right: a ? { n: a.next, text: a.text.slice(1), kind: "+" } : null });
    }
    dels = []; adds = [];
  };
  for (const line of lines) {
    const source = line.old !== undefined || line.next !== undefined;
    if (source && line.text[0] === "-") { if (adds.length) flush(); dels.push(line); continue; }
    if (source && line.text[0] === "+") { adds.push(line); continue; }
    flush();
    if (source) rows.push({ line, left: { n: line.old, text: line.text.slice(1), kind: " " }, right: { n: line.next, text: line.text.slice(1), kind: " " } });
    else rows.push({ line, left: null, right: null, meta: line.text });
  }
  flush();
  return rows;
}

/** The selected lines of one file, for a review comment the composer receives. */
type Pick = { from: number; to: number; code: string };

function PatchBody({ file, copy, open, layout, find, all, onComment }: {
  file: FilePatch; copy: (text: string) => Promise<void>; open?: (path: string) => void;
  layout: Layout; find: string; all: boolean; onComment?: (text: string) => void;
}) {
  const { t } = useLanguage();
  const [largeOpen, expand] = useState(false);
  const [copied, setCopied] = useState<"copied" | "clipboardUnavailable" | null>(null);
  const [engine, setEngine] = useState<Hljs | null>(null);
  const [pick, setPick] = useState<Pick | null>(null);
  const [note, setNote] = useState("");
  const large = file.lines.length > 300 || file.lines.some(l => l.text.length > 4000);
  const needle = find.trim().toLowerCase();
  const hit = (text: string) => needle !== "" && text.toLowerCase().includes(needle);
  // A file holding a match unfolds (T3: find opens matching files).
  const visible = !large || largeOpen || file.lines.some(l => hit(l.text));
  useEffect(() => {
    if (visible) void import("highlight.js/lib/common").then(m => setEngine(m.default), () => {});
  }, [visible]);
  const lang = file.path.split(".").at(-1)?.toLowerCase();
  const code = useMemo(() => {
    if (!visible) return null;
    if (layout === "split") return splitRows(file.lines).map(({ left, right, meta, line }, i) => meta !== undefined
      ? <div key={i} className="checkpoint-line checkpoint-split" data-kind="meta" data-match={hit(meta) || undefined}><code>{meta}</code></div>
      : <div key={i} className="checkpoint-line checkpoint-split" data-line={line.next ?? line.old} data-match={hit(line.text) || undefined}>
        {[left, right].map((side, s) => side ? <span key={s} className="checkpoint-side" data-kind={side.kind}><small>{side.n}</small>
          <code>{side.kind === " " ? " " : side.kind}<Code text={side.text} lang={lang} engine={engine} /></code></span>
          : <span key={s} className="checkpoint-side" data-kind="empty" />)}
      </div>);
    return file.lines.map(({ text, old, next }, i) => {
      const source = old !== undefined || next !== undefined;
      return <div key={i} className="checkpoint-line" data-kind={source ? text[0] : "meta"} data-line={next ?? old} data-match={hit(text) || undefined}>
        <small>{old}</small><small>{next}</small>
        {source ? <code>{text[0]}<Code text={text.slice(1)} lang={lang} engine={engine} /></code> : <code>{text}</code>}
      </div>;
    });
  }, [engine, file, visible, layout, lang, needle]);
  // Selecting lines offers a review comment on them (T3 inline diff comments).
  const select = () => {
    if (!onComment) return;
    const selection = document.getSelection();
    if (!selection || selection.isCollapsed || !selection.anchorNode || !selection.focusNode) return;
    const row = (node: Node) => (node instanceof Element ? node : node.parentElement)?.closest<HTMLElement>(".checkpoint-line[data-line]");
    const a = row(selection.anchorNode), b = row(selection.focusNode);
    if (!a || !b) return;
    const rows = [...a.parentElement!.querySelectorAll<HTMLElement>(".checkpoint-line[data-line]")];
    const [i, j] = [rows.indexOf(a), rows.indexOf(b)].sort((x, y) => x - y);
    if (i! < 0) return;
    const chosen = rows.slice(i, j! + 1);
    const numbers = chosen.map(r => Number(r.dataset.line));
    setPick({ from: Math.min(...numbers), to: Math.max(...numbers), code: chosen.map(r => r.querySelector("code:last-of-type")?.textContent ?? "").join("\n") });
    setNote("");
  };
  const firstLine = file.lines.find(l => l.next !== undefined)?.next;
  const where = pick ? t(pick.from === pick.to ? "diffCommentLine" : "diffCommentLines").replace("{from}", String(pick.from)).replace("{to}", String(pick.to)) : "";
  return <section className="checkpoint-file" data-file={file.path}><header><b>{file.path}</b><span className="checkpoint-file-actions">
    {open && <button className="changed-action" onClick={() => open(firstLine ? `${file.path}#L${firstLine}` : file.path)}>{t("diffOpenFile")}</button>}
    <button className="changed-action" onClick={async () => {
    try { await copy(file.path); setCopied("copied"); } catch { setCopied("clipboardUnavailable"); }
  }}>{t("diffCopyPath")}</button></span></header>{copied && <small role="status">{t(copied)}</small>}
    {large && <button className="changed-action" aria-expanded={visible} onClick={() => expand(!largeOpen)}>{t(visible ? "hideDiff" : "diffExpand")}</button>}
    {visible && <div className="checkpoint-code" data-layout={layout} data-all={all || undefined} onMouseUp={select}>{code}</div>}
    {pick && onComment && <form className="checkpoint-comment" onSubmit={e => {
      e.preventDefault();
      if (!note.trim()) return;
      onComment(`${file.path} ${where}\n\`\`\`${lang ?? ""}\n${pick.code}\n\`\`\`\n${note.trim()}`);
      setPick(null);
    }}>
      <label>{t("diffCommentOn").replace("{where}", where)}
        <textarea autoFocus rows={2} value={note} onChange={e => setNote(e.target.value)} onKeyDown={e => { if (e.key === "Escape") setPick(null); }} /></label>
      <span className="checkpoint-file-actions">
        <button type="submit" className="changed-action primary" disabled={!note.trim()}>{t("diffCommentAdd")}</button>
        <button type="button" className="changed-action" onClick={() => setPick(null)}>{t("gitCancel")}</button></span>
    </form>}
  </section>;
}

function Contents({ patch, fallback, copy, open, layout, find, onComment }: {
  patch: ChatDiff; fallback: string; copy: (path: string) => Promise<void>; open?: (path: string) => void;
  layout: Layout; find: { text: string; index: number; onCount: (n: number) => void }; onComment?: (text: string) => void;
}) {
  const { t } = useLanguage();
  const { files, truncated } = useMemo(() => parsePatch(patch, fallback), [patch, fallback]);
  const [path, select] = useState("");
  const [allFiles, setAllFiles] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const tree = useMemo(() => fileTree(files), [files]);
  // Find looks through every file, so it shows them all (T3: scroll through all files).
  const all = allFiles || find.text.trim() !== "";
  const file = files.find(f => f.path === path) ?? files[0];
  const { onCount, index, text } = find;
  const shown = useRef("");
  useEffect(() => {
    const hits = [...body.current?.querySelectorAll<HTMLElement>("[data-match]") ?? []];
    onCount(hits.length);
    const at = index % Math.max(hits.length, 1);
    hits.forEach((el, i) => el.toggleAttribute("data-current", i === at));
    // Scroll only when the search or the chosen match changes, never on an unrelated render.
    const key = `${text}\n${at}\n${hits.length}`;
    if (hits.length && shown.current !== key) hits[at]?.scrollIntoView?.({ block: "center" });
    shown.current = key;
  });
  const choose = (next: string) => {
    select(next);
    if (all) body.current?.querySelector(`[data-file="${CSS.escape(next)}"]`)?.scrollIntoView?.({ block: "start" });
  };
  return <div className="checkpoint-body" ref={body}>{truncated && <p role="status">{t("diffTruncated")}</p>}{file ? <>
    <nav aria-label={t("changedFiles")} className="checkpoint-tree">
      {files.length > 1 && <label className="checkpoint-all"><input type="checkbox" checked={all} disabled={find.text.trim() !== ""}
        onChange={e => setAllFiles(e.target.checked)} />{t("diffAllFiles")}</label>}
      <Branch tree={tree} selected={file.path} select={choose} /></nav>
    {(all ? files : [file]).map(f => <PatchBody key={f.path} file={f} copy={copy} open={open} layout={layout} find={find.text} all={all} onComment={onComment} />)}
  </> : <p className="md-note">{t("diffEmpty")}</p>}</div>;
}

/** Where a diff comes from: the agent's turns, or the checkout itself (T3's diff source picker). */
type Scope = "turn" | "thread" | "working-tree" | "branch-range" | "commits";

export function CheckpointPanel({ data, thread, initialRun, onClose, onOpenFile, onComment }: {
  data: DesktopData; thread: ChatThread; initialRun: string | null; onClose: () => void;
  /** Opens a changed file in the viewer (`path#L<n>` at its first changed line). */
  onOpenFile?: (path: string) => void;
  /** Adds a review comment on selected lines to the composer. */
  onComment?: (text: string) => void;
}) {
  const [layout, setLayout] = useState<Layout>(readLayout);
  const [whitespace, setWhitespace] = useState(false);
  const [find, setFind] = useState("");
  const [hit, setHit] = useState(0);
  const [hits, setHits] = useState(0);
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
    // The whitespace option is sent only when it is on, so the default request stays as before.
    const ws = whitespace ? { ignoreWhitespace: true } : null;
    const source = (s: ReviewSource) => review && (ws ? review(thread.id, s, ws) : review(thread.id, s));
    const promise = scope === "working-tree" || scope === "branch-range" ? source({ kind: scope })
      : scope === "commits" ? (commits === "error" ? Promise.reject(new Error("commits"))
        : commit ? source({ kind: "commit", sha: commit.sha })
          : commits ? Promise.resolve({ diff: "", repositories: [] }) : null)
        : run && data.turnDiff ? (ws ? data.turnDiff(thread.id, run, ws) : data.turnDiff(thread.id, run))
          : data.threadDiff && (ws ? data.threadDiff(thread.id, ws) : data.threadDiff(thread.id));
    promise?.then(d => { if (current) setResult(d); }, () => { if (current) setResult("error"); });
    return () => { current = false; };
  }, [data, thread.id, thread.updatedAt, latest, run, scope, commit, commits, whitespace]);
  const step = (by: number) => setHit(n => hits ? (n + by + hits) % hits : 0);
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
      {run && <Select size="sm" className="checkpoint-pick" aria-label={t("diffThisTurn")} selectedKey={run} onSelectionChange={key => choose(String(key))}>
        {turns.map(turn => <SelectItem key={turn.runId} id={turn.runId}>{t("diffTurn").replace("{n}", String(turn.ordinal))}</SelectItem>)}</Select>}
      {commit && commits && commits !== "error" && <Select size="sm" className="checkpoint-pick" aria-label={t("diffCommits")} selectedKey={commit.sha} onSelectionChange={key => setSha(String(key))}>
        {commits.list.map(c => <SelectItem key={c.sha} id={c.sha} textValue={c.subject}>{`${c.sha.slice(0, 7)} ${c.subject}`}</SelectItem>)}</Select>}
    </div>
    <div className="checkpoint-controls checkpoint-view">
      <span role="radiogroup" aria-label={t("diffLayout")} className="md-toggle">
        {(["unified", "split"] as const).map(l => <button key={l} type="button" role="radio" aria-checked={layout === l} onClick={() => {
          setLayout(l);
          try { localStorage.setItem(LAYOUT_KEY, l); } catch { /* this session only */ }
        }}>{t(l === "unified" ? "diffUnified" : "diffSplit")}</button>)}
      </span>
      <label className="checkpoint-ws"><input type="checkbox" checked={whitespace} onChange={e => setWhitespace(e.target.checked)} />{t("diffHideWhitespace")}</label>
      <SearchField compact wrapperClassName="checkpoint-find" aria-label={t("diffFind")} placeholder={t("diffFind")} value={find}
        onChange={e => { setFind(e.target.value); setHit(0); }}
        onKeyDown={e => { if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); } if (e.key === "Escape" && find) { e.stopPropagation(); setFind(""); } }} />
      {find.trim() && <small role="status" className="checkpoint-find-count">{hits ? `${(hit % hits) + 1}/${hits}` : t("fileNoMatches")}</small>}
    </div>
    {title && <p className="checkpoint-source-title" title={title}>{title}</p>}
    {result === "error" ? <p role="alert" className="md-note">{t("diffError")}</p> : result === null
      ? <p role="status" className="md-note">{t("diffLoading")}</p>
      : scope === "commits" && commits && commits !== "error" && !commits.list.length ? <p className="md-note">{t("diffNoCommits")}</p>
        : <Contents copy={data.copyMarkdownCode} patch={result} fallback={thread.changes?.[0]?.path ?? t("changes")}
          open={onOpenFile && scope !== "commits" ? onOpenFile : undefined} layout={layout} onComment={onComment}
          find={{ text: find, index: hit, onCount: setHits }} />}
  </aside>;
}
