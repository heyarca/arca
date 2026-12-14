import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { filterPalette, imeActive } from "../data/commandPalette";
import type { PaletteCommand, PaletteThread } from "../data/commandPalette";
import type { ThreadSearchHit } from "../data/contract";
import { useLanguage } from "../strings/language";
import { SearchField } from "./SearchField";
import "../styles/swift-chat.css";
import "../styles/command-palette.css";

type Row = (PaletteCommand | PaletteThread) & { section: "commands" | "threads" | "messages" };
const SECTION_LABEL = { commands: "cpCommands", threads: "recentChats", messages: "cpMessages" } as const;

/** ⌘K: a centered, fuzzy-filtered list of the app's own commands and recent chats. The field keeps focus; the list follows it. */
export function CommandPalette({ commands, threads, search, onRun, onClose }: {
  commands: PaletteCommand[]; threads: PaletteThread[]; onRun: (row: PaletteCommand | PaletteThread) => void; onClose: () => void;
  /** The engine's message search: chats whose text matches show under "In messages". */
  search?: (query: string) => Promise<ThreadSearchHit[]>;
}) {
  const { t } = useLanguage();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const composing = useRef(false);
  const commitFrame = useRef<number | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const shown = filterPalette(commands, threads, query);
  const [found, setFound] = useState<{ query: string; hits: ThreadSearchHit[] } | null>(null);
  const needle = query.trim();
  const messageQuery = !needle.startsWith(">") && needle.length >= 2 ? needle : null;
  useEffect(() => {
    if (!search || !messageQuery) return;
    let current = true;
    const timer = setTimeout(() => {
      search(messageQuery).then((hits) => { if (current) setFound({ query: messageQuery, hits }); }, () => { if (current) setFound({ query: messageQuery, hits: [] }); });
    }, 250);
    return () => { current = false; clearTimeout(timer); };
  }, [search, messageQuery]);
  const titled = new Map(threads.map((thread) => [thread.id, thread]));
  const listed = new Set(shown.threads.map(({ id }) => id));
  const byMessage = (messageQuery && found?.query === messageQuery ? found.hits : []).flatMap((hit) => {
    const thread = titled.get(hit.threadId);
    if (!thread || listed.has(hit.threadId)) return [];
    listed.add(hit.threadId);
    return [{ ...thread, shortcut: undefined, detail: hit.snippet }];
  });
  const rows: Row[] = [
    ...shown.commands.map((row): Row => ({ ...row, section: "commands" })),
    ...shown.threads.map((row): Row => ({ ...row, section: "threads" })),
    ...byMessage.map((row): Row => ({ ...row, section: "messages" })),
  ];
  const current = Math.min(active, Math.max(rows.length - 1, 0));
  // Focus returns to where it was when the palette closes.
  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    field.current?.focus();
    return () => { if (before?.isConnected) before.focus(); if (commitFrame.current !== null) cancelAnimationFrame(commitFrame.current); };
  }, []);
  useLayoutEffect(() => { list.current?.querySelector<HTMLElement>("[aria-selected=\"true\"]")?.scrollIntoView?.({ block: "nearest" }); }, [current, rows]);

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    const { isComposing, keyCode } = event.nativeEvent;
    // Keys that belong to the Korean IME never move or run anything (Esc cancels the composition, Enter commits it).
    if (composing.current || imeActive({ isComposing, keyCode })) return;
    if (event.key === "Tab") { event.preventDefault(); return; }
    if (event.key === "Escape") { event.preventDefault(); onClose(); return; }
    if ((event.key === "ArrowDown" || event.key === "ArrowUp") && rows.length) {
      event.preventDefault();
      setActive((current + (event.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
      return;
    }
    // Enter right after a composition ends is the IME's own (WebKit reports it after compositionend).
    if (event.key === "Enter" && commitFrame.current === null && !event.repeat && !event.shiftKey && rows[current]) {
      event.preventDefault();
      onRun(rows[current]!);
    }
  }

  const id = "command-palette";
  return <div className="cp-scrim" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
    <div className="cp" role="dialog" aria-modal="true" aria-label={t("cpTitle")} data-testid="command-palette">
      <SearchField ref={field} wrapperClassName="cp-search" type="text" role="combobox" aria-expanded="true" aria-controls={`${id}-list`} aria-autocomplete="list"
        aria-activedescendant={rows.length ? `${id}-${current}` : undefined} aria-label={t("cpTitle")} placeholder={t("cpPlaceholder")}
        autoComplete="off" autoCorrect="off" spellCheck={false} value={query}
        onChange={(event) => { setQuery(event.target.value); setActive(0); }}
        onCompositionStart={() => { composing.current = true; if (commitFrame.current !== null) { cancelAnimationFrame(commitFrame.current); commitFrame.current = null; } }}
        onCompositionEnd={() => { composing.current = false; commitFrame.current = requestAnimationFrame(() => { commitFrame.current = null; }); }}
        onKeyDown={keyDown} />
      {rows.length > 0 ? <ul ref={list} id={`${id}-list`} className="cp-list" role="listbox" aria-label={t("cpTitle")}>
        {rows.map((row, i) => <li key={`${row.section}:${row.id}`} role="presentation">
          {(i === 0 || rows[i - 1]!.section !== row.section) && <span className="composer-menu-group" aria-hidden="true">{t(SECTION_LABEL[row.section])}</span>}
          <div role="option" id={`${id}-${i}`} aria-selected={i === current} className="composer-menu-item cp-item"
            onMouseDown={(event) => event.preventDefault()} onMouseEnter={() => setActive(i)} onClick={() => onRun(row)}>
            <span className="composer-menu-name cp-label">{row.label}{"detail" in row && row.detail && <span className="cp-detail">{row.detail}</span>}</span>
            {row.shortcut && <kbd className="cp-key">{row.shortcut}</kbd>}
          </div>
        </li>)}
      </ul> : <p className="composer-menu-status" role="status">{t("cpEmpty")}</p>}
      <p className="cp-hint" aria-hidden="true">{t("cpHint")}</p>
    </div>
  </div>;
}
