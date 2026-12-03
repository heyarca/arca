import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { imeActive, useRegisterCommands } from "../data/commandPalette";
import type { DesktopData, ProjectAction, ProjectActions } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { outputText, readTabs, saveTabs, stepTab, terminalLimit } from "./terminalTabs";
import { previewUrl, terminalUrlDetector } from "./previewUrl";
import "../styles/terminal-preview.css";

function theme() {
  const css = getComputedStyle(document.documentElement);
  const pick = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return { background: pick("--surface", "#f7f5f2"), foreground: pick("--ink", "#1d1b19"), cursor: "#e8572a", selectionBackground: "rgb(232 87 42 / 25%)" };
}

type PanelProps = { data: DesktopData; owner: string; threadId: string | null; folder: string | null; onClose(): void; onPreview(url: string): void;
  /** Adds terminal output under the composer draft. */
  onSendOutput?(text: string): void };
type Handle = { text(): string; clear(): void };

export function TerminalPanel({ data, owner, threadId, folder, onClose, onPreview, onSendOutput }: PanelProps) {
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
  const split = tabs.split ?? null;
  const panes = split ? split.slots : [active];
  const handles = useRef(new Map<number, Handle>());
  // A tab outside the split ends the split view; both terminals stay as tabs.
  const select = (slot: number) => {
    if (split?.slots.includes(slot)) { setTabs(value => ({ ...value, active: slot })); return; }
    setFresh(null); setRename(null); setServer(null); setCwd(null); setCloseFailed(false);
    setTabs(value => ({ ...value, active: slot, split: null }));
  };
  const freeSlot = () => {
    let slot = 0;
    while (tabs.items.some(tab => tab.slot === slot)) slot++;
    return slot;
  };
  const add = () => {
    if (!enabled || closing || tabs.items.length >= terminalLimit) return;
    const slot = freeSlot();
    select(slot);
    setFresh(slot);
    setTabs(value => ({ ...value, items: [...value.items, { slot, name: "" }] }));
  };
  // ⌘D beside, ⇧⌘D below (T3 terminal.split / splitVertical); two panes at most.
  const canSplit = enabled && !closing && !split && tabs.items.length < terminalLimit;
  const splitPane = (vertical: boolean) => {
    if (!canSplit) return;
    const slot = freeSlot();
    setFresh(slot); setRename(null);
    setTabs(value => ({ items: [...value.items, { slot, name: "" }], active: slot, split: { slots: [value.active, slot], vertical } }));
  };
  const step = (by: 1 | -1) => { if (tabs.items.length > 1 && !closing) select(stepTab(tabs.items, active, by)); };
  const [cleared, setCleared] = useState(false);
  const clear = () => {
    handles.current.get(active)?.clear();
    if (threadId && data.clearTerminal) data.clearTerminal(threadId, active).catch(() => setCleared(true));
  };
  const sendOutput = () => {
    const text = handles.current.get(active)?.text();
    if (text && onSendOutput) onSendOutput("```console\n" + text + "\n```");
  };
  useRegisterCommands("terminal", [
    ...(enabled && !closing && tabs.items.length < terminalLimit ? [{ id: "terminal-new", label: t("terminalNew"), shortcut: "⌘T", run: add }] : []),
    ...(canSplit ? [{ id: "terminal-split", label: t("terminalSplit"), shortcut: "⌘D", run: () => splitPane(false) },
      { id: "terminal-split-down", label: t("terminalSplitDown"), shortcut: "⇧⌘D", run: () => splitPane(true) }] : []),
    ...(enabled ? [{ id: "terminal-clear", label: t("terminalClear"), run: clear }] : []),
    ...(enabled && onSendOutput ? [{ id: "terminal-send", label: t("terminalSendOutput"), run: sendOutput }] : []),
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
        // Closing one pane of a split leaves the other.
        const partner = split?.slots.find(slot => slot !== active);
        const next = partner !== undefined ? partner : items[Math.min(tabs.items.findIndex(tab => tab.slot === active), items.length - 1)]!.slot;
        setRename(null); setCloseFailed(false);
        if (partner === undefined) { setFresh(null); setServer(null); setCwd(null); }
        setTabs({ items, active: next, split: null });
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
    if (!(e.metaKey || e.ctrlKey) || e.altKey) return;
    const key = e.key.toLowerCase();
    const run = !e.repeat && !imeActive(e.nativeEvent);
    if (!e.shiftKey && (key === "t" || key === "n")) {
      // ⌘T / ⌘N in the terminal add a tab (T3: terminal.new); mid-IME the key is swallowed, not passed on to ⌘N new chat.
      e.preventDefault(); e.stopPropagation(); if (run) add();
    } else if (key === "d") {
      // ⌘D / ⇧⌘D split the terminal here; the chat's ⌘D (diff) stays outside it.
      e.preventDefault(); e.stopPropagation(); if (run) splitPane(e.shiftKey);
    } else if (e.shiftKey && (e.code === "BracketLeft" || e.code === "BracketRight")) {
      // ⇧⌘[ / ⇧⌘] step through terminal tabs while the terminal has focus (T3), not threads.
      e.preventDefault(); e.stopPropagation(); if (run) step(e.code === "BracketLeft" ? -1 : 1);
    }
  }}>
    <header className="terminal-head">
      <Icon name="terminal" />
      <div className="term-tabs" role="tablist" aria-label={t("terminal")}>
        {tabs.items.map(tab => <button type="button" key={tab.slot} role="tab" aria-selected={active === tab.slot} data-split={(split?.slots.includes(tab.slot) && tab.slot !== active) || undefined}
          disabled={closing} onClick={() => { if (tab.slot !== active) select(tab.slot); }} onDoubleClick={() => setRename(tabName(tab))}>{tabName(tab)}</button>)}
      </div>
      <button type="button" className="icon-button subtle" aria-label={t("terminalNew")} title={t("terminalNew") + " (⌘T)"} disabled={!enabled || closing || tabs.items.length >= terminalLimit} onClick={add}><Icon name="plus" /></button>
      {enabled && <button type="button" className="icon-button subtle" aria-label={t("terminalRename")} title={t("terminalRename")} disabled={closing} onClick={() => setRename(tabName(tabs.items.find(tab => tab.slot === active)!))}><Icon name="edit" /></button>}
      {enabled && <button type="button" className="icon-button subtle" aria-label={t("terminalSplit")} title={t("terminalSplit") + " (⌘D)"} disabled={!canSplit} onClick={() => splitPane(false)}><Icon name="split" /></button>}
      {enabled && data.clearTerminal && <button type="button" className="preview-text" disabled={closing} onClick={clear}>{t("terminalClear")}</button>}
      {enabled && onSendOutput && <button type="button" className="preview-text" disabled={closing} title={t("terminalSendOutputHint")} onClick={sendOutput}>{t("terminalSendOutput")}</button>}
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
    {cleared && <p role="alert" className="terminal-note">{t("terminalClearFailed")}</p>}
    {!threadId ? <p className="terminal-note">{t("terminalNoWorktree")}</p> : !data.openTerminal
      ? <p className="terminal-note">{t("terminalUnavailable")}</p>
      : <div className="terminal-panes" data-split={split ? (split.vertical ? "vertical" : "horizontal") : undefined}>
        {panes.map(slot => <TerminalBody key={slot} open={data.openTerminal!} threadId={threadId} slot={slot} fresh={fresh === slot} focused={slot === active}
          onUrl={setServer} onFolder={setCwd} onReady={ready} onFocus={() => { if (slot !== active) setTabs(value => ({ ...value, active: slot })); }}
          onHandle={handle => { if (handle) handles.current.set(slot, handle); else handles.current.delete(slot); }} />)}
      </div>}
  </section>;
}

function TerminalBody({ open, threadId, slot, fresh, focused = true, onUrl, onFolder, onReady, onFocus, onHandle }: {
  open: NonNullable<DesktopData["openTerminal"]>; threadId: string; slot: number; fresh: boolean; focused?: boolean;
  onUrl(url: string): void; onFolder(cwd: string): void; onReady?(slot: number): void;
  onFocus?(): void; onHandle?(handle: Handle | null): void;
}) {
  const handleRef = useRef(onHandle);
  handleRef.current = onHandle;
  // Whether this pane started a new shell is decided once; a later split must not reattach it.
  const startedFresh = useRef(fresh);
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
    const session = open(threadId, { cols: term.cols, rows: term.rows, slot, resume: !startedFresh.current && attempt === 0 }, chunk => {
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
    handleRef.current?.({
      clear: () => term.clear(),
      text: () => {
        const buffer = term.buffer.active;
        const rows: string[] = [];
        for (let i = 0; i < buffer.length; i++) rows.push(buffer.getLine(i)?.translateToString(true) ?? "");
        return outputText(term.getSelection(), rows);
      },
    });
    return () => { handleRef.current?.(null); appearance.disconnect(); scheme?.removeEventListener("change", retheme); observer.disconnect(); typed.dispose(); resized.dispose(); session.close(); term.dispose(); };
  }, [open, threadId, slot, attempt, onUrl, onFolder]);
  return <div className="terminal-pane" data-focused={focused || undefined} onFocusCapture={onFocus} onMouseDown={onFocus}>
    {ended && <p className="terminal-note" role="status">{t(ended === "exit" ? "terminalExited" : "terminalDisconnected")} <button className="button" type="button" onClick={() => setAttempt(n => n + 1)}>{t("terminalReconnect")}</button></p>}
    <div ref={host} className="terminal-host" /></div>;
}
