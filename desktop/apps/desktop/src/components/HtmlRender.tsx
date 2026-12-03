import { useEffect, useRef, useState } from "react";
import type { ChatActivity } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

type Render = NonNullable<ChatActivity["htmlRender"]>;

/// A visual reply the agent published (T3 html_render): its page runs sandboxed in an opaque
/// origin above the reply. Full screen gives it the whole window; Escape returns.
/// The HTML is read as data and shown with srcdoc, so the page's address is `about:srcdoc` and
/// never carries the daemon proxy's secret path (a page that could read it could drive the daemon).
export function HtmlRenders({ rows, load }: { rows: ChatActivity[]; load: (id: string) => Promise<string> }) {
  const renders = rows.flatMap(row => row.htmlRender ? [row.htmlRender] : []);
  return <>{renders.map(render => <Frame key={render.id} render={render} load={load} />)}</>;
}

function Frame({ render, load }: { render: Render; load: (id: string) => Promise<string> }) {
  const { t } = useLanguage();
  const [full, setFull] = useState(false);
  const [html, setHtml] = useState<string | null>(null);
  // Read once per page: the chat re-renders while a run works and hands a new `load` each time.
  const loader = useRef(load);
  loader.current = load;
  useEffect(() => {
    let current = true;
    loader.current(render.id).then(page => { if (current) setHtml(page); }, () => { if (current) setHtml(""); });
    return () => { current = false; };
  }, [render.id]);
  if (html === "") return null;
  return <figure className="html-render" data-full={full || undefined} onKeyDown={e => { if (e.key === "Escape" && full) { e.stopPropagation(); setFull(false); } }}>
    <figcaption><span>{render.title}</span>
      <button type="button" className="icon-button subtle" aria-label={t(full ? "renderExitFull" : "renderFull")} title={t(full ? "renderExitFull" : "renderFull")}
        aria-pressed={full} onClick={() => setFull(!full)}><Icon name={full ? "close" : "display"} /></button></figcaption>
    {html !== null && <iframe title={render.title} srcDoc={html} sandbox="allow-scripts allow-popups" referrerPolicy="no-referrer"
      style={full ? undefined : { height: `${render.height}px` }} />}
  </figure>;
}
