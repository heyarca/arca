import { useEffect, useRef, useState } from "react";
import type { ContentMatch, DesktopData, FileEntry } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { SearchField } from "./SearchField";
import "../styles/markdown-panel.css";

export type FileMode = "tree" | "find" | "grep";

/// The chat folder's files (T3's file pane): a tree read one folder at a time, ⌘P to find a file by
/// name, ⇧⌘F to search contents. Opening a result hands `path` (or `path#L<n>`) to the viewer.
export function FileBrowser({ data, scope, mode, onMode, onOpen, onClose }: {
  data: DesktopData; scope: string; mode: FileMode; onMode: (mode: FileMode) => void;
  onOpen: (path: string) => void; onClose: () => void;
}) {
  const { t } = useLanguage();
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  useEffect(() => { if (mode !== "tree") input.current?.focus(); }, [mode]);
  const searching = mode !== "tree" || query.trim() !== "";
  return <aside className="md-panel file-browser" aria-label={t("fileBrowser")}>
    <header className="md-panel-head"><Icon name="note" /><b>{t("fileBrowser")}</b>
      <span className="md-panel-tools">
        <span role="radiogroup" aria-label={t("fileBrowser")} className="md-toggle">
          <button type="button" role="radio" aria-checked={mode !== "grep"} onClick={() => onMode("tree")}>{t("fileNames")}</button>
          <button type="button" role="radio" aria-checked={mode === "grep"} onClick={() => onMode("grep")}>{t("fileContents")}</button>
        </span>
        <button type="button" className="icon-button subtle" aria-label={t("fileBrowserClose")} title={t("fileBrowserClose")} onClick={onClose}><Icon name="close" /></button>
      </span>
    </header>
    <div className="file-browser-search">
      <SearchField compact ref={input} spellCheck={false} value={query} maxLength={256}
        aria-label={t(mode === "grep" ? "fileGrepPlaceholder" : "fileFindPlaceholder")}
        placeholder={t(mode === "grep" ? "fileGrepPlaceholder" : "fileFindPlaceholder")}
        onChange={e => { setQuery(e.target.value); if (mode === "tree" && e.target.value) onMode("find"); }}
        onKeyDown={e => { if (e.key === "Escape" && query) { e.stopPropagation(); setQuery(""); if (mode === "find") onMode("tree"); } }} />
    </div>
    <div className="md-panel-body file-browser-body">
      {mode === "grep" ? <Grep data={data} scope={scope} query={query} onOpen={onOpen} />
        : searching ? <Find data={data} scope={scope} query={query} onOpen={onOpen} />
          : <Folder data={data} scope={scope} dir="" onOpen={onOpen} />}
    </div>
  </aside>;
}

function Folder({ data, scope, dir, onOpen }: { data: DesktopData; scope: string; dir: string; onOpen: (path: string) => void }) {
  const { t } = useLanguage();
  const [list, setList] = useState<{ entries: FileEntry[]; truncated: boolean } | "error" | null>(null);
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  useEffect(() => {
    let live = true;
    data.listFiles?.(scope, dir).then(v => { if (live) setList(v); }, () => { if (live) setList("error"); });
    return () => { live = false; };
  }, [data, scope, dir]);
  if (list === "error") return <p className="md-note" role="alert">{t("fileListError")}</p>;
  if (!list) return <p className="md-note" role="status">{t("loading")}</p>;
  const sorted = [...list.entries].sort((a, b) => a.kind === b.kind ? a.path.localeCompare(b.path) : a.kind === "directory" ? -1 : 1);
  return <ul className="file-tree" role={dir ? "group" : "tree"} aria-label={dir ? undefined : t("fileBrowser")}>
    {sorted.map(entry => {
      const name = entry.path.split("/").at(-1) ?? entry.path;
      if (entry.kind === "file") return <li key={entry.path} role="treeitem" aria-selected={false}>
        <button type="button" data-ignored={entry.ignored || undefined} title={entry.path} onClick={() => onOpen(entry.path)}>{name}</button></li>;
      const expanded = open.has(entry.path);
      return <li key={entry.path} role="treeitem" aria-expanded={expanded} aria-selected={false}>
        <button type="button" className="file-dir" data-ignored={entry.ignored || undefined} title={entry.path} onClick={() => setOpen(current => {
          const next = new Set(current);
          if (expanded) next.delete(entry.path); else next.add(entry.path);
          return next;
        })}>{name}</button>
        {expanded && <Folder data={data} scope={scope} dir={entry.path} onOpen={onOpen} />}
      </li>;
    })}
    {list.truncated && <li className="md-note">{t("fileListTruncated")}</li>}
  </ul>;
}

/** Waits a moment after typing so each keystroke is not its own search. */
function useSettled(value: string, ms = 150) {
  const [settled, setSettled] = useState(value);
  useEffect(() => { const timer = setTimeout(() => setSettled(value), ms); return () => clearTimeout(timer); }, [value, ms]);
  return settled;
}

function Find({ data, scope, query, onOpen }: { data: DesktopData; scope: string; query: string; onOpen: (path: string) => void }) {
  const { t } = useLanguage();
  const settled = useSettled(query.trim());
  const [found, setFound] = useState<{ q: string; entries: FileEntry[]; truncated: boolean } | "error" | null>(null);
  useEffect(() => {
    if (!settled || !data.findFiles) { setFound(null); return; }
    let live = true;
    data.findFiles(scope, settled).then(v => { if (live) setFound({ q: settled, ...v }); }, () => { if (live) setFound("error"); });
    return () => { live = false; };
  }, [data, scope, settled]);
  if (!settled) return <p className="md-note">{t("fileFindHint")}</p>;
  if (found === "error") return <p className="md-note" role="alert">{t("fileListError")}</p>;
  if (!found) return <p className="md-note" role="status">{t("loading")}</p>;
  const files = found.entries.filter(e => e.kind === "file");
  if (!files.length) return <p className="md-note">{t("fileNoMatches")}</p>;
  return <ul className="file-results" aria-label={t("fileFindPlaceholder")}>{files.map(e => <li key={e.path}>
    <button type="button" onClick={() => onOpen(e.path)}><b>{e.path.split("/").at(-1)}</b><small>{e.path}</small></button></li>)}
    {found.truncated && <li className="md-note">{t("fileListTruncated")}</li>}</ul>;
}

function Grep({ data, scope, query, onOpen }: { data: DesktopData; scope: string; query: string; onOpen: (path: string) => void }) {
  const { t } = useLanguage();
  const [flags, setFlags] = useState({ caseSensitive: false, wholeWord: false, regex: false });
  const settled = useSettled(query, 250);
  const [found, setFound] = useState<{ matches: ContentMatch[]; truncated: boolean; regexError?: string | null } | "error" | null>(null);
  useEffect(() => {
    if (!settled || !data.searchFileContents) { setFound(null); return; }
    let live = true;
    setFound(null);
    data.searchFileContents(scope, { query: settled, ...flags }).then(v => { if (live) setFound(v); }, () => { if (live) setFound("error"); });
    return () => { live = false; };
  }, [data, scope, settled, flags]);
  const toggle = (key: keyof typeof flags, label: string, title: string) =>
    <button type="button" aria-pressed={flags[key]} aria-label={title} title={title} onClick={() => setFlags(f => ({ ...f, [key]: !f[key] }))}>{label}</button>;
  const groups = new Map<string, ContentMatch[]>();
  if (found && found !== "error") for (const m of found.matches) groups.set(m.path, [...groups.get(m.path) ?? [], m]);
  return <>
    <div className="file-grep-flags">{toggle("caseSensitive", "Aa", t("fileMatchCase"))}{toggle("wholeWord", "ab", t("fileWholeWord"))}{toggle("regex", ".*", t("fileRegex"))}</div>
    {!settled ? <p className="md-note">{t("fileGrepHint")}</p>
      : found === "error" ? <p className="md-note" role="alert">{t("fileListError")}</p>
        : !found ? <p className="md-note" role="status">{t("loading")}</p>
          : <>{found.regexError && <p className="md-note" role="status">{t("fileRegexFallback")}</p>}
            {groups.size === 0 ? <p className="md-note">{t("fileNoMatches")}</p> : <ul className="file-results" aria-label={t("fileContents")}>
              {[...groups].map(([path, rows]) => <li key={path}><b title={path}>{path}</b><ul>{rows.map(m =>
                <li key={m.lineNumber}><button type="button" onClick={() => onOpen(`${m.path}#L${m.lineNumber}`)}>
                  <small>{m.lineNumber}</small><code>{marked(m)}</code></button></li>)}</ul></li>)}
              {found.truncated && <li className="md-note">{t("fileListTruncated")}</li>}</ul>}</>}
  </>;
}

/** The line with its matches in <mark>; ranges are UTF-16 offsets into the line. */
function marked(m: ContentMatch) {
  const parts = [];
  let at = 0;
  for (const { start, end } of [...m.matchRanges].sort((a, b) => a.start - b.start)) {
    if (start < at || end > m.lineContent.length) continue;
    parts.push(m.lineContent.slice(at, start), <mark key={start}>{m.lineContent.slice(start, end)}</mark>);
    at = end;
  }
  parts.push(m.lineContent.slice(at));
  return parts;
}
