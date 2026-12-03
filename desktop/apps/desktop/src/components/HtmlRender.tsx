import { useState } from "react";
import type { ChatActivity } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

type Render = NonNullable<ChatActivity["htmlRender"]>;

/// A visual reply the agent published (T3 html_render): its page runs sandboxed in an opaque
/// origin above the reply. Full screen gives it the whole window; Escape returns.
export function HtmlRenders({ rows, src }: { rows: ChatActivity[]; src: (id: string) => string | null }) {
  const renders = rows.flatMap(row => row.htmlRender ? [row.htmlRender] : []);
  return <>{renders.map(render => { const url = src(render.id); return url ? <Frame key={render.id} render={render} url={url} /> : null; })}</>;
}

function Frame({ render, url }: { render: Render; url: string }) {
  const { t } = useLanguage();
  const [full, setFull] = useState(false);
  return <figure className="html-render" data-full={full || undefined} onKeyDown={e => { if (e.key === "Escape" && full) { e.stopPropagation(); setFull(false); } }}>
    <figcaption><span>{render.title}</span>
      <button type="button" className="icon-button subtle" aria-label={t(full ? "renderExitFull" : "renderFull")} title={t(full ? "renderExitFull" : "renderFull")}
        aria-pressed={full} onClick={() => setFull(!full)}><Icon name={full ? "close" : "display"} /></button></figcaption>
    <iframe title={render.title} src={url} sandbox="allow-scripts allow-popups" referrerPolicy="no-referrer" loading="lazy"
      style={full ? undefined : { height: `${render.height}px` }} />
  </figure>;
}
