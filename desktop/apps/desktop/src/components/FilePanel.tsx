import { useEffect, useMemo, useRef, useState } from "react";
import type { DesktopData, WorkspaceFile } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { MarkdownPanel } from "./MarkdownPanel";
import { Select, SelectItem } from "./Select";
import "../styles/markdown-panel.css";

type Hljs = typeof import("highlight.js").default;
let hljs: Promise<Hljs> | null = null;
const highlighter = () => (hljs ??= import("highlight.js/lib/common").then((m) => m.default));

/** Product names of the editors T3 can launch (not translated). */
const EDITOR_NAMES: Record<string, string> = {
  cursor: "Cursor", trae: "Trae", kiro: "Kiro", vscode: "VS Code", "vscode-insiders": "VS Code Insiders", vscodium: "VSCodium",
  zed: "Zed", antigravity: "Antigravity", idea: "IntelliJ IDEA", aqua: "Aqua", clion: "CLion", datagrip: "DataGrip",
  dataspell: "DataSpell", goland: "GoLand", phpstorm: "PhpStorm", pycharm: "PyCharm", rider: "Rider", rubymine: "RubyMine",
  rustrover: "RustRover", webstorm: "WebStorm",
};
const EDITOR_KEY = "arca.files.editor";

/** `path#L12` opens at line 12 (search results and diff headers use it). */
export function splitLine(target: string): { path: string; line: number | null } {
  const match = /^(.*)#L(\d+)$/.exec(target);
  return match ? { path: match[1]!, line: Number(match[2]) } : { path: target, line: null };
}

/** Rows of a CSV/TSV file; quoted fields may hold separators, quotes ("") and line breaks. */
export function parseDelimited(text: string, separator: string, maxRows = 1000): string[][] {
  const rows: string[][] = [];
  let row: string[] = [], field = "", quoted = false;
  for (let i = 0; i < text.length && rows.length < maxRows; i++) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') { field += '"'; i++; }
      else if (c === '"') quoted = false;
      else field += c;
    } else if (c === '"' && field === "") quoted = true;
    else if (c === separator) { row.push(field); field = ""; }
    else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      row.push(field); rows.push(row); row = []; field = "";
    } else field += c;
  }
  if ((field || row.length) && rows.length < maxRows) { row.push(field); rows.push(row); }
  return rows;
}

/// A file of the chat's folder beside the conversation: Markdown reads as a document, code with line
/// numbers and syntax colors, CSV/TSV as a table, images as images. Anything else opens in an app.
export function FilePanel(props: { data: DesktopData; path: string; threadId: string; onClose: () => void; onOpenFile: (path: string) => void }) {
  const { path, line } = splitLine(props.path);
  if (/\.(md|markdown)$/i.test(path) || !props.data.readWorkspaceFile) return <MarkdownPanel {...props} path={path} />;
  return <FileView {...props} path={path} line={line} />;
}

function FileView({ data, path, line, threadId, onClose }: { data: DesktopData; path: string; line: number | null; threadId: string; onClose: () => void }) {
  const { t } = useLanguage();
  const [file, setFile] = useState<WorkspaceFile | "error" | null>(null);
  const [engine, setEngine] = useState<Hljs | null>(null);
  const [source, setSource] = useState(false);
  const [editors, setEditors] = useState<string[]>([]);
  const [editor, setEditor] = useState(() => { try { return localStorage.getItem(EDITOR_KEY) ?? ""; } catch { return ""; } });
  const [failed, setFailed] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let live = true;
    setFile(null);
    data.readWorkspaceFile!(path, threadId).then(f => { if (live) setFile(f); }, () => { if (live) setFile("error"); });
    return () => { live = false; };
  }, [data, path, threadId]);
  useEffect(() => {
    let live = true;
    data.listEditors?.().then(list => { if (live) setEditors(list); }, () => undefined);
    return () => { live = false; };
  }, [data]);
  const text = file && file !== "error" && file.kind === "text" ? file.text ?? "" : null;
  const ext = path.split(".").at(-1)?.toLowerCase() ?? "";
  const table = ext === "csv" || ext === "tsv";
  useEffect(() => { if (text !== null && !table && text.length < 400_000) void highlighter().then(setEngine, () => undefined); }, [text, table]);
  const lines = useMemo(() => {
    if (text === null) return null;
    const rows = text.split("\n");
    if (rows.at(-1) === "") rows.pop();
    const lang = engine && engine.getLanguage(ext) ? ext : null;
    return rows.map(row => lang && engine && row.length < 4000 ? engine.highlight(row, { language: lang, ignoreIllegals: true }).value : null);
  }, [text, engine, ext]);
  useEffect(() => {
    if (!line || !lines) return;
    body.current?.querySelector(`[data-line="${line}"]`)?.scrollIntoView?.({ block: "center" });
  }, [line, lines]);
  const chosen = editors.includes(editor) ? editor : editors[0] ?? "";
  const open = (id: string) => {
    if (!data.openFileInEditor || !file || file === "error") return;
    setFailed(false);
    data.openFileInEditor(file.path, threadId, { editor: id, ...(line ? { line } : {}) }).catch(() => setFailed(true));
  };
  const name = path.split("/").filter(Boolean).at(-1) ?? path;
  const rows = text !== null && table && !source ? parseDelimited(text, ext === "tsv" ? "\t" : ",") : null;
  const resolved = file && file !== "error" ? file.path : path;
  return <aside className="md-panel file-panel" aria-label={`${t("filePanel")}: ${name}`}>
    <header className="md-panel-head">
      <Icon name="note" />
      <b title={resolved}>{name}</b>
      <span className="md-panel-tools">
        {table && <span role="radiogroup" aria-label={t("mdSource")} className="md-toggle">
          <button type="button" role="radio" aria-checked={!source} onClick={() => setSource(false)}>{t("fileTable")}</button>
          <button type="button" role="radio" aria-checked={source} onClick={() => setSource(true)}>{t("mdSource")}</button>
        </span>}
        {data.openFileInEditor && editors.length > 0 && <span className="file-open">
          <button type="button" className="changed-action" disabled={!file || file === "error"} onClick={() => open(chosen)}>
            {t("fileOpenIn").replace("{editor}", editorName(chosen, t("fileDefaultApp")))}</button>
          {editors.length > 1 && <Select size="sm" aria-label={t("fileEditor")} selectedKey={chosen} onSelectionChange={key => {
            const id = String(key);
            setEditor(id);
            try { localStorage.setItem(EDITOR_KEY, id); } catch { /* this session only */ }
          }}>{editors.map(id => <SelectItem key={id} id={id}>{editorName(id, t("fileDefaultApp"))}</SelectItem>)}</Select>}
        </span>}
        <button type="button" className="icon-button subtle" aria-label={t("mdClose")} title={t("mdClose")} onClick={onClose}><Icon name="close" /></button>
      </span>
    </header>
    <div className="md-panel-body file-panel-body" ref={body}>
      {failed && <p className="md-note" role="alert">{t("editorError")}</p>}
      {file === "error" ? <p className="md-note" role="alert">{t("fileLoadError")}</p>
        : !file ? <p className="md-note" role="status">{t("loading")}</p>
          : file.kind === "image" ? <div className="file-image">{data.markdownImageUrl?.(file.path, file.path, threadId)
            ? <img alt={name} src={data.markdownImageUrl(file.path, file.path, threadId)!} /> : <p className="md-note">{t("fileNoPreview")}</p>}</div>
            : file.kind !== "text" ? <div className="md-note"><p>{t(file.kind === "pdf" ? "filePdf" : "fileBinary")}</p>
              {editors.includes("file-manager") && <button type="button" className="changed-action" onClick={() => open("file-manager")}>
                {t("fileOpenIn").replace("{editor}", t("fileDefaultApp"))}</button>}</div>
              : <>{file.truncated && <p className="md-note" role="status">{t("fileTruncated")}</p>}
                {rows ? <div className="file-table"><table><tbody>{rows.map((cells, r) => <tr key={r}>{cells.map((cell, c) =>
                  r === 0 ? <th key={c} scope="col">{cell}</th> : <td key={c}>{cell}</td>)}</tr>)}</tbody></table></div>
                  : <pre className="file-code" data-lang={ext}>{text!.split("\n").slice(0, lines!.length || 1).map((row, i) =>
                    <div key={i} className="file-line" data-line={i + 1} aria-current={line === i + 1 || undefined}>
                      <small>{i + 1}</small>
                      {lines![i] ? <code className="hljs" dangerouslySetInnerHTML={{ __html: lines![i]! }} /> : <code>{row}</code>}
                    </div>)}</pre>}</>}
    </div>
  </aside>;
}

function editorName(id: string, fallback: string) {
  return id === "file-manager" ? fallback : EDITOR_NAMES[id] ?? id;
}
