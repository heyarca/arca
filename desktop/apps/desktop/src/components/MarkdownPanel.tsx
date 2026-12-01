import { pollWhileVisible } from "../data/visiblePolling";
import { parse } from "@arca/markdown/core";
import { render } from "@arca/markdown/react";
import "@arca/markdown/react/style.css";
import { useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/markdown-panel.css";

type Hljs = typeof import("highlight.js").default;
let hljs: Promise<Hljs> | null = null;
// Loaded on the first document, so the chat never pays for the highlighter.
const highlighter = () => (hljs ??= import("highlight.js/lib/common").then((m) => m.default));

const RELOAD_MS = 1500;

/// A Markdown file the agent linked or wrote, read like a document (Notion/Obsidian), never as a
/// raw editor. Source shows the text; the file reloads when it changes on disk.
export function MarkdownPanel({ data, path, threadId, onClose, onOpenFile, read, title, errorText, prepare, embedded }: {
  data: DesktopData; path: string; threadId: string; onClose: () => void; onOpenFile: (path: string) => void;
  /** Reads the document from somewhere other than a chat folder (Memory's local notes). */
  read?: (path: string) => Promise<{ path: string; markdown: string; mtimeMs: number }>;
  title?: string;
  errorText?: string;
  /** Applied to the text for the rendered view only; Source keeps the file as written. */
  prepare?: (markdown: string) => string;
  /** Fills the page it sits in instead of docking as a side panel. */
  embedded?: boolean;
}) {
  const { t } = useLanguage();
  const [file, setFile] = useState<{ path: string; markdown: string; mtimeMs: number } | "error" | null>(null);
  const [source, setSource] = useState(false);
  const [engine, setEngine] = useState<Hljs | null>(null);
  const [updated, setUpdated] = useState(false);
  useEffect(() => { void highlighter().then(setEngine, () => undefined); }, []);
  useEffect(() => {
    if (!read && !data.readMarkdownFile) { setFile("error"); return; }
    let alive = true;
    let last = -1;
    setFile(null);
    const load = async () => {
      try {
        const next = await (read ? read(path) : data.readMarkdownFile!(path, threadId));
        if (!alive || next.mtimeMs === last) return;
        if (last !== -1) { setUpdated(true); setTimeout(() => setUpdated(false), 2000); }
        last = next.mtimeMs;
        setFile(next);
      } catch { if (alive && last === -1) setFile("error"); }
    };
    const stop = pollWhileVisible(load, RELOAD_MS);
    return () => { alive = false; stop(); };
  }, [data, path, threadId, read]);
  const doc = useMemo(() => file && typeof file === "object" ? parse(prepare ? prepare(file.markdown) : file.markdown, { profile: "arca" }) : null, [file, prepare]);
  const resolved = file && typeof file === "object" ? file.path : path;
  const name = title ?? resolved.split("/").filter(Boolean).at(-1) ?? resolved;
  const highlightCode = (code: string, language: string | null): ReactNode | null => {
    if (!engine) return null;
    const lang = language?.trim().split(/\s/)[0]?.toLowerCase();
    const html = lang && engine.getLanguage(lang) ? engine.highlight(code, { language: lang }).value : engine.highlightAuto(code).value;
    // highlight.js escapes the code; the markup is only its token spans.
    return <span className="hljs" dangerouslySetInnerHTML={{ __html: html }} />;
  };
  return (
    <aside className="md-panel" data-embedded={embedded || undefined} aria-label={`${t("mdPanel")}: ${name}`}>
      <header className="md-panel-head">
        <Icon name="note" />
        <b title={resolved}>{name}</b>
        {updated && <span className="md-updated" role="status">{t("mdUpdated")}</span>}
        <span className="md-panel-tools">
          <span role="radiogroup" aria-label={t("mdSource")} className="md-toggle">
            <button type="button" role="radio" aria-checked={!source} onClick={() => setSource(false)}>{t("mdRendered")}</button>
            <button type="button" role="radio" aria-checked={source} onClick={() => setSource(true)}>{t("mdSource")}</button>
          </span>
          {!read && data.openFileInEditor && typeof file === "object" && file && <button type="button" className="changed-action" onClick={() => { void data.openFileInEditor!(file.path, threadId).catch(() => undefined); }}>{t("openInEditor")}</button>}
          <button type="button" className="icon-button subtle" aria-label={t("mdClose")} title={t("mdClose")} onClick={onClose}><Icon name="close" /></button>
        </span>
      </header>
      <div className="md-panel-body">
        {file === "error" ? <p className="md-note" role="alert">{errorText ?? t("mdLoadError")}</p>
          : !file || !doc ? <p className="md-note" role="status">{t("loading")}</p>
            : source ? <pre className="md-source">{file.markdown}</pre>
              : <article className="md-document">{render(doc, "wiki", {
                labels: { copy: t("copyCode"), table: t("table"), code: t("code"), checkedTask: t("checked"), uncheckedTask: t("unchecked") },
                lang: /\p{Script=Hangul}/u.test(file.markdown) ? "ko" : "en",
                onCopyCode: (code) => data.copyMarkdownCode(code),
                onOpenLink: (url) => data.openMarkdownLink(url),
                onOpenFile: (next) => onOpenFile(next.startsWith("/") ? next : file.path.slice(0, file.path.lastIndexOf("/") + 1) + next.replace(/^\.\//, "")),
                resolveImage: (src) => data.markdownImageUrl?.(src, file.path, threadId) ?? null,
                highlightCode,
              })}</article>}
      </div>
    </aside>
  );
}
