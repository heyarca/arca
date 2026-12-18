import { useEffect, useRef, useState } from "react";
import type { DesktopData, LocalServer } from "../data/contract";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { previewAddress, previewUrl } from "./previewUrl";
import "../styles/terminal-preview.css";

const TAB_LIMIT = 6;
/** Viewport widths (T3 device presets); "fill" uses the panel's width. */
const VIEWPORTS = { fill: null, tablet: 768, phone: 390 } as const;
type Viewport = keyof typeof VIEWPORTS;
type Tab = { id: number; url: string };

/// The in-app preview of local dev servers, in tabs (T3 preview). Opening a URL that already has
/// a tab selects it; the engine's scan of listening servers offers ones not open yet.
export function PreviewPanel({ initial, data, onClose }: { initial: string; data: DesktopData; onClose(): void }) {
  const { t } = useLanguage();
  const next = useRef(1);
  const [tabs, setTabs] = useState<Tab[]>(() => [{ id: 0, url: initial }]);
  const [active, setActive] = useState(0);
  const [viewport, setViewport] = useState<Viewport>("fill");
  const [servers, setServers] = useState<LocalServer[]>([]);
  const open = (url: string) => {
    const known = previewUrl(url) && tabs.find(tab => previewUrl(tab.url) === previewUrl(url));
    if (known) { setActive(known.id); return; }
    if (tabs.length >= TAB_LIMIT) { setTabs(list => list.map(tab => tab.id === active ? { ...tab, url } : tab)); return; }
    const id = next.current++;
    setTabs(list => [...list, { id, url }]);
    setActive(id);
  };
  // A new URL handed in (a terminal link, a project action) opens in its own tab.
  const seen = useRef(initial);
  useEffect(() => {
    if (initial === seen.current) return;
    seen.current = initial;
    open(initial);
  });
  useEffect(() => {
    if (!data.localServers) return;
    let live = true;
    const scan = async () => { try { const found = await data.localServers!(); if (live) setServers(found.servers); } catch { /* keep the last scan */ } };
    const stop = pollWhileVisible(scan, 5000);
    return () => { live = false; stop(); };
  }, [data]);
  const close = (id: number) => {
    const rest = tabs.filter(tab => tab.id !== id);
    if (!rest.length) { onClose(); return; }
    setTabs(rest);
    if (id === active) setActive(rest[Math.max(0, tabs.findIndex(tab => tab.id === id) - 1)]!.id);
  };
  const openUrls = new Set(tabs.map(tab => previewUrl(tab.url)));
  const offered = servers.filter(server => !openUrls.has(previewUrl(server.url)));
  const label = (url: string) => { const u = previewUrl(url); return u ? new URL(u).host : t("previewNewTab"); };
  return <aside className="dev-preview" aria-label={t("previewTitle")}>
    <header className="preview-toolbar"><Icon name="globe" /><b>{t("previewTitle")}</b>
      <span role="radiogroup" aria-label={t("previewViewport")} className="preview-viewports">
        {(Object.keys(VIEWPORTS) as Viewport[]).map(v => <button key={v} type="button" role="radio" aria-checked={viewport === v}
          onClick={() => setViewport(v)}>{t(v === "fill" ? "previewFill" : v === "tablet" ? "previewTablet" : "previewPhone")}</button>)}
      </span>
      <button type="button" className="icon-button subtle" aria-label={t("previewClose")} onClick={onClose}><Icon name="close" /></button>
    </header>
    <div className="term-tabs preview-tabs" role="tablist" aria-label={t("previewTitle")}>
      {tabs.map(tab => <span key={tab.id} className="preview-tab">
        <button type="button" role="tab" aria-selected={tab.id === active} title={tab.url} onClick={() => setActive(tab.id)}>{label(tab.url)}</button>
        {tabs.length > 1 && <button type="button" className="preview-tab-close" aria-label={t("previewCloseTab").replace("{name}", label(tab.url))} onClick={() => close(tab.id)}><Icon name="close" /></button>}
      </span>)}
      {tabs.length < TAB_LIMIT && <button type="button" className="preview-text" aria-label={t("previewNewTab")} title={t("previewNewTab")} onClick={() => open("")}><Icon name="plus" /></button>}
    </div>
    {offered.length > 0 && <div className="preview-servers" role="group" aria-label={t("previewServers")}>
      <span>{t("previewServers")}</span>
      {offered.slice(0, 4).map(server => <button key={server.url} type="button" className="preview-text detected-server" title={server.processName ?? server.url}
        onClick={() => open(server.url)}>{`:${server.port}`}{server.processName ? ` ${server.processName}` : ""}</button>)}
    </div>}
    {tabs.map(tab => <PreviewTab key={tab.id} hidden={tab.id !== active} initial={tab.url} data={data} width={VIEWPORTS[viewport]}
      onUrl={url => setTabs(list => list.map(item => item.id === tab.id ? { ...item, url } : item))} />)}
  </aside>;
}

function PreviewTab({ initial, data, hidden, width, onUrl }: { initial: string; data: DesktopData; hidden: boolean; width: number | null; onUrl(url: string): void }) {
  const { t } = useLanguage();
  const [address, setAddress] = useState(initial);
  const [source, setSource] = useState(previewUrl(initial));
  const [current, setCurrent] = useState(source);
  const [attempt, setAttempt] = useState(0);
  const [error, setError] = useState<"previewInvalid" | "previewFailed" | null>(null);
  const guest = useRef<HTMLElement | null>(null);
  const urlRef = useRef(onUrl);
  urlRef.current = onUrl;
  useEffect(() => {
    const view = guest.current;
    if (!view) return;
    const navigated = (event: Event) => {
      if (!("url" in event) || ("isMainFrame" in event && !event.isMainFrame)) return;
      const next = previewUrl(event.url);
      if (next) { setAddress(next); setCurrent(next); setError(null); urlRef.current(next); }
    };
    const failed = (event: Event) => {
      if ("isMainFrame" in event && event.isMainFrame && "errorCode" in event && event.errorCode !== -3) setError("previewFailed");
    };
    view.addEventListener("did-navigate", navigated);
    view.addEventListener("did-navigate-in-page", navigated);
    view.addEventListener("did-fail-load", failed);
    return () => {
      view.removeEventListener("did-navigate", navigated);
      view.removeEventListener("did-navigate-in-page", navigated);
      view.removeEventListener("did-fail-load", failed);
    };
  }, [source, attempt]);
  const load = (next: string | null) => {
    if (!next) { setError("previewInvalid"); return; }
    setError(null); setSource(next); setCurrent(next); setAddress(next); setAttempt(n => n + 1); urlRef.current(next);
  };
  return <div className="preview-tab-body" hidden={hidden}>
    <form className="preview-location" onSubmit={e => { e.preventDefault(); load(previewAddress(address)); }}>
      <button type="button" className="icon-button subtle" aria-label={t("previewReload")} title={t("previewReload")} disabled={!current} onClick={() => load(current)}><Icon name="sync" /></button>
      <input autoFocus={!initial && !hidden} aria-label={t("previewAddress")} placeholder={t("previewAddress")} value={address} onChange={e => setAddress(e.target.value)} spellCheck={false} />
      <button className="preview-text" type="submit">{t("previewGo")}</button>
      <button type="button" className="preview-text" disabled={!current} onClick={() => { if (current) void data.openMarkdownLink(current).catch(() => setError("previewFailed")); }}>{t("previewBrowser")}</button>
    </form>
    {error && <p role="alert" className="terminal-note">{t(error)}</p>}
    {source && <div className="preview-stage" data-device={width ? "" : undefined}>
      <webview ref={node => { guest.current = node; }} key={attempt} src={source} partition="arca-dev-preview"
        style={width ? { width: `${width}px`, flex: "0 0 auto" } : undefined} />
    </div>}
  </div>;
}
