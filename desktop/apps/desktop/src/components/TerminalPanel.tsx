import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { imeActive, useRegisterCommands } from "../data/commandPalette";
import type { DesktopData, ProjectAction, ProjectActions } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { readTabs, saveTabs, terminalLimit } from "./terminalTabs";
import { previewUrl, terminalUrlDetector } from "./previewUrl";
import "../styles/terminal-preview.css";

function theme() {
  const css = getComputedStyle(document.documentElement);
  const pick = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return { background: pick("--surface", "#f7f5f2"), foreground: pick("--ink", "#1d1b19"), cursor: "#e8572a", selectionBackground: "rgb(232 87 42 / 25%)" };
}

type PanelProps = { data: DesktopData; owner: string; threadId: string | null; folder: string | null; onClose(): void; onPreview(url: string): void };

export function TerminalPanel({ data, owner, threadId, folder, onClose, onPreview }: PanelProps) {
  const { t } = useLanguage();
  const key = "arca.terminal.tabs." + JSON.stringify([owner, threadId]);
  const [tabs, setTabs] = useState(() => readTabs(key));
  const [fresh, setFresh] = useState<number | null>(() => {
    try { return localStorage.getItem(key) ? null : 0; } catch { return 0; }
  });
  const [rename, setRename] = useState<string | null>(null);
  const [closing, setClosing] = useState(false);
  const [closeFailed, setCloseFailed] = useState(false);
  const [server, setServer] = useState<string | null>(null);
  const [cwd, setCwd] = useState<string | null>(null);
  const shownFolder = cwd ?? folder;
  const active = tabs.active;
  const enabled = Boolean(threadId && data.openTerminal);
  useEffect(() => { saveTabs(key, tabs); }, [key, tabs]);
  // Project actions (T3 scripts): each run gets its own tab when one is free and types the saved
  // command once that tab's shell is attached.
  const [actions, setActions] = useState<ProjectActions | null>(null);
  const [actionsOpen, setActionsOpen] = useState(false);
  const [actionFailed, setActionFailed] = useState(false);
  const pending = useRef(new Map<number, ProjectAction>());
  useEffect(() => {
    if (!threadId || !data.projectActions) { setActions(null); return; }
    let live = true;
    data.projectActions(threadId).then(v => { if (live) setActions(v); }, () => { if (live) setActions(null); });
    return () => { live = false; };
  }, [data, threadId]);
  const runAction = (action: ProjectAction) => {
    setActionsOpen(false); setActionFailed(false);
    if (!threadId || !action.id || !data.runProjectAction || closing) return;
    const url = action.previewUrl ? previewUrl(action.previewUrl) : null;
    if (url) { if (action.autoOpenPreview) onPreview(url); else setServer(url); }
    if (tabs.items.length < terminalLimit) {
      let slot = 0;
      while (tabs.items.some(tab => tab.slot === slot)) slot++;
      pending.current.set(slot, action);
      select(slot);
      setFresh(slot);
      setTabs(value => ({ ...value, items: [...value.items, { slot, name: action.name }], active: slot }));
    } else {
      data.runProjectAction(threadId, active, action.id).catch(() => setActionFailed(true));
    }
  };
  const ready = (slot: number) => {
    const action = pending.current.get(slot);
    if (!action?.id || !threadId || !data.runProjectAction) return;
    pending.current.delete(slot);
    data.runProjectAction(threadId, slot, action.id).catch(() => setActionFailed(true));
  };
  const importActions = async () => {
    if (!threadId || !data.importProjectActions) return;
    setActionFailed(false);
    try { setActions(await data.importProjectActions(threadId)); } catch { setActionFailed(true); }
  };
  const saved = actions?.actions.filter(a => a.id) ?? [];
  const select = (slot: number) => {
    setFresh(null); setRename(null); setServer(null); setCwd(null); setCloseFailed(false);
    setTabs(value => ({ ...value, active: slot }));
  };
  const add = () => {
    if (!enabled || closing || tabs.items.length >= terminalLimit) return;
    let slot = 0;
    while (tabs.items.some(tab => tab.slot === slot)) slot++;
    select(slot);
    setFresh(slot);
    setTabs(value => ({ ...value, items: [...value.items, { slot, name: "" }] }));
  };
  useRegisterCommands("terminal", [
    ...(enabled && !closing && tabs.items.length < terminalLimit ? [{ id: "terminal-new", label: t("terminalNew"), shortcut: "⌘T", run: add }] : []),
    ...(enabled && !closing ? saved.map(a => ({ id: "action-" + a.id, label: t("actionRun").replace("{name}", a.name), run: () => runAction(a) })) : []),
  ]);
  const closeTab = async () => {
    if (!threadId || !data.closeTerminal || closing) return;
    setClosing(true); setCloseFailed(false);
    try {
      await data.closeTerminal(threadId, active);
      const items = tabs.items.filter(tab => tab.slot !== active);
      if (!items.length) {
        try { localStorage.removeItem(key); } catch { /* Storage is optional. */ }
        onClose();
      } else {
        const next = items[Math.min(tabs.items.findIndex(tab => tab.slot === active), items.length - 1)]!;
        select(next.slot);
        setTabs({ items, active: next.slot });
      }
    } catch { setCloseFailed(true); }
    finally { setClosing(false); }
  };
  const tabName = (tab: { name: string; slot: number }) => tab.name || t("terminal") + " " + (tab.slot + 1);
  const commitName = () => {
    if (rename !== null) setTabs(value => ({ ...value, items: value.items.map(tab => tab.slot === active ? { ...tab, name: rename.trim() } : tab) }));
    setRename(null);
  };
  return <section className="terminal-panel" aria-label={t("terminal")} onKeyDownCapture={e => {
    if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && (e.key.toLowerCase() === "t" || e.key.toLowerCase() === "n")) {
      // ⌘T / ⌘N in the terminal add a tab (T3: terminal.new); mid-IME the key is swallowed, not passed on to ⌘N new chat.
      e.preventDefault(); e.stopPropagation(); if (!e.repeat && !imeActive(e.nativeEvent)) add();
    }
  }}>
    <header className="terminal-head">
      <Icon name="terminal" />
      <div className="term-tabs" role="tablist" aria-label={t("terminal")}>
        {tabs.items.map(tab => <button type="button" key={tab.slot} role="tab" aria-selected={active === tab.slot}
          disabled={closing} onClick={() => { if (tab.slot !== active) select(tab.slot); }} onDoubleClick={() => setRename(tabName(tab))}>{tabName(tab)}</button>)}
      </div>
      <button type="button" className="icon-button subtle" aria-label={t("terminalNew")} title={t("terminalNew") + " (⌘T)"} disabled={!enabled || closing || tabs.items.length >= terminalLimit} onClick={add}><Icon name="plus" /></button>
      {enabled && <button type="button" className="icon-button subtle" aria-label={t("terminalRename")} title={t("terminalRename")} disabled={closing} onClick={() => setRename(tabName(tabs.items.find(tab => tab.slot === active)!))}><Icon name="edit" /></button>}
      {data.closeTerminal && enabled && <button type="button" className="icon-button subtle" aria-label={t("terminalCloseTab")} title={t("terminalCloseTab")} disabled={closing} onClick={() => void closeTab()}><Icon name="close" /></button>}
      {enabled && actions && (saved.length > 0 || actions.importable.length > 0 || actions.file === "invalid") && <span className="term-actions"
        onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setActionsOpen(false); }}>
        <button type="button" className="preview-text" aria-haspopup="menu" aria-expanded={actionsOpen} disabled={closing} onClick={() => setActionsOpen(open => !open)}>
          <Icon name="play" />{t("actions")}</button>
        {actionsOpen && <div role="menu" aria-label={t("actions")} className="term-actions-menu" onKeyDown={e => { if (e.key === "Escape") setActionsOpen(false); }}>
          {saved.map(a => <button key={a.id} type="button" role="menuitem" title={a.command} onClick={() => runAction(a)}>
            <b>{a.name}</b>{a.runOnWorktreeCreate && <small>{t("actionOnWorktree")}</small>}</button>)}
          {actions.importable.length > 0 && data.importProjectActions && <button type="button" role="menuitem" className="term-actions-import" onClick={() => void importActions()}
            title={actions.importable.map(a => a.name + ": " + a.command).join("\n")}>
            {t("actionImport").replace("{count}", String(actions.importable.length))}</button>}
          {actions.file === "invalid" && <p className="terminal-note" role="note">{t("actionFileInvalid")}</p>}
        </div>}
      </span>}
      <span className="terminal-folder" title={shownFolder ?? undefined}>{shownFolder && t("terminalIn").replace("{folder}", shownFolder.split("/").filter(Boolean).at(-1) ?? shownFolder)}</span>
      {data.closeTerminal && <><button className="preview-text" type="button" onClick={() => onPreview("")}>{t("previewManual")}</button>
      {server && <button className="preview-text detected-server" type="button" title={server} onClick={() => onPreview(server)}>{t("previewOpen")}</button>}</>}
      <button type="button" className="icon-button subtle" aria-label={t("closeTerminal")} title={t("closeTerminal")} onClick={onClose}><Icon name="sidebarRight" /></button>
    </header>
    {rename !== null && <form className="term-rename" onSubmit={e => { e.preventDefault(); commitName(); }}>
      <input autoFocus aria-label={t("terminalRename")} maxLength={48} value={rename} onFocus={e => e.target.select()} onChange={e => setRename(e.target.value)}
        onBlur={commitName} onKeyDown={e => { if (e.key === "Escape") setRename(null); }} />
    </form>}
    {closeFailed && <p role="alert" className="terminal-note">{t("terminalCloseFailed")}</p>}
    {actionFailed && <p role="alert" className="terminal-note">{t("actionFailed")}</p>}
    {!threadId ? <p className="terminal-note">{t("terminalNoWorktree")}</p> : !data.openTerminal
      ? <p className="terminal-note">{t("terminalUnavailable")}</p>
      : <TerminalBody key={active} open={data.openTerminal} threadId={threadId} slot={active} fresh={fresh === active} onUrl={setServer} onFolder={setCwd} onReady={ready} />}
  </section>;
}

function TerminalBody({ open, threadId, slot, fresh, onUrl, onFolder, onReady }: {
  open: NonNullable<DesktopData["openTerminal"]>; threadId: string; slot: number; fresh: boolean;
  onUrl(url: string): void; onFolder(cwd: string): void; onReady?(slot: number): void;
}) {
  const readyRef = useRef(onReady);
  readyRef.current = onReady;
  const { t } = useLanguage();
  const host = useRef<HTMLDivElement>(null);
  const [ended, setEnded] = useState<"exit" | "error" | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!host.current) return;
    setEnded(null);
    const term = new Terminal({ fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace", fontSize: 12.5, lineHeight: 1.25, cursorBlink: true, theme: theme(), allowProposedApi: false });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host.current);
    fit.fit();
    const detect = terminalUrlDetector();
    const session = open(threadId, { cols: term.cols, rows: term.rows, slot, resume: !fresh && attempt === 0 }, chunk => {
      term.write(chunk);
      const url = detect(chunk);
      if (url) onUrl(url);
    }, reason => { term.options.disableStdin = true; setEnded(reason); }, cwd => { onFolder(cwd); readyRef.current?.(slot); });
    const typed = term.onData(chunk => session.write(chunk));
    const resized = term.onResize(({ cols, rows }) => session.resize(cols, rows));
    const observer = new ResizeObserver(() => { try { fit.fit(); } catch { /* hidden */ } });
    observer.observe(host.current);
    const scheme = window.matchMedia?.("(prefers-color-scheme: dark)");
    const retheme = () => { term.options.theme = theme(); };
    scheme?.addEventListener("change", retheme);
    const appearance = new MutationObserver(retheme);
    appearance.observe(document.documentElement, { attributes: true, attributeFilter: ["data-appearance"] });
    term.focus();
    return () => { appearance.disconnect(); scheme?.removeEventListener("change", retheme); observer.disconnect(); typed.dispose(); resized.dispose(); session.close(); term.dispose(); };
  }, [open, threadId, slot, fresh, attempt, onUrl, onFolder]);
  return <>{ended && <p className="terminal-note" role="status">{t(ended === "exit" ? "terminalExited" : "terminalDisconnected")} <button className="button" type="button" onClick={() => setAttempt(n => n + 1)}>{t("terminalReconnect")}</button></p>}
    <div ref={host} className="terminal-host" /></>;
}
