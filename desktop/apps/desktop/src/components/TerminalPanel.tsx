import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

function theme(): { background: string; foreground: string; cursor: string; selectionBackground: string } {
  const css = getComputedStyle(document.documentElement);
  const pick = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return { background: pick("--surface", "#f7f5f2"), foreground: pick("--ink", "#1d1b19"), cursor: "#e8572a", selectionBackground: "rgb(232 87 42 / 25%)" };
}

/// T3's bottom terminal: the engine's PTY for this chat thread, in the thread's folder.
export function TerminalPanel({ data, threadId, folder, onClose }: { data: DesktopData; threadId: string | null; folder: string | null; onClose: () => void }) {
  const { t } = useLanguage();
  const host = useRef<HTMLDivElement>(null);
  const id = threadId ?? "scratch";
  useEffect(() => {
    if (!host.current || !data.openTerminal) return;
    const term = new Terminal({ fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace", fontSize: 12.5, lineHeight: 1.25, cursorBlink: true, theme: theme(), allowProposedApi: false });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host.current);
    fit.fit();
    const session = data.openTerminal(id, { cols: term.cols, rows: term.rows }, (chunk) => term.write(chunk));
    const typed = term.onData((chunk) => session.write(chunk));
    const resized = term.onResize(({ cols, rows }) => session.resize(cols, rows));
    const observer = new ResizeObserver(() => { try { fit.fit(); } catch { /* hidden */ } });
    observer.observe(host.current);
    const scheme = window.matchMedia?.("(prefers-color-scheme: dark)");
    const retheme = () => { term.options.theme = theme(); };
    scheme?.addEventListener("change", retheme);
    term.focus();
    return () => { scheme?.removeEventListener("change", retheme); observer.disconnect(); typed.dispose(); resized.dispose(); session.close(); term.dispose(); };
  }, [data, id]);
  return (
    <section className="terminal-panel" aria-label={t("terminal")}>
      <header className="terminal-head">
        <Icon name="terminal" /><b>{t("terminal")}</b>
        {folder && <span className="terminal-folder" title={folder}>{t("terminalIn").replace("{folder}", folder.split("/").filter(Boolean).at(-1) ?? folder)}</span>}
        <button type="button" className="icon-button subtle" aria-label={t("closeTerminal")} title={t("closeTerminal")} onClick={onClose}><Icon name="close" /></button>
      </header>
      {data.openTerminal ? <div ref={host} className="terminal-host" /> : <p className="terminal-note">{t("terminalUnavailable")}</p>}
    </section>
  );
}
