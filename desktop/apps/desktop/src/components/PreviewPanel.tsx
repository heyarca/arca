import { useEffect, useRef, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { previewAddress, previewUrl } from "./previewUrl";
import "../styles/terminal-preview.css";

export function PreviewPanel({ initial, data, onClose }: { initial: string; data: DesktopData; onClose(): void }) {
  const { t } = useLanguage();
  const [address, setAddress] = useState(initial);
  const [source, setSource] = useState(previewUrl(initial));
  const [current, setCurrent] = useState(source);
  const [attempt, setAttempt] = useState(0);
  const [error, setError] = useState<"previewInvalid" | "previewFailed" | null>(null);
  const guest = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const view = guest.current;
    if (!view) return;
    const navigated = (event: Event) => {
      if (!("url" in event) || ("isMainFrame" in event && !event.isMainFrame)) return;
      const next = previewUrl(event.url);
      if (next) { setAddress(next); setCurrent(next); setError(null); }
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
    setError(null); setSource(next); setCurrent(next); setAddress(next); setAttempt(n => n + 1);
  };
  return <aside className="dev-preview" aria-label={t("previewTitle")}>
    <header className="preview-toolbar"><Icon name="globe" /><b>{t("previewTitle")}</b>
      <button type="button" className="icon-button subtle" aria-label={t("previewReload")} title={t("previewReload")} disabled={!current} onClick={() => load(current)}><Icon name="sync" /></button>
      <button type="button" className="preview-text" disabled={!current} onClick={() => { if (current) void data.openMarkdownLink(current).catch(() => setError("previewFailed")); }}>{t("previewBrowser")}</button>
      <button type="button" className="icon-button subtle" aria-label={t("previewClose")} onClick={onClose}><Icon name="close" /></button>
    </header>
    <form className="preview-location" onSubmit={e => { e.preventDefault(); load(previewAddress(address)); }}>
      <input autoFocus={!initial} aria-label={t("previewAddress")} placeholder={t("previewAddress")} value={address} onChange={e => setAddress(e.target.value)} spellCheck={false} />
      <button className="preview-text" type="submit">{t("previewGo")}</button>
    </form>
    {error && <p role="alert" className="terminal-note">{t(error)}</p>}
    {source && <webview ref={node => { guest.current = node; }} key={attempt} src={source} partition="arca-dev-preview" />}
  </aside>;
}
