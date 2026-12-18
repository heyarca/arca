// One note in Memory's right pane: a Notion-style block editor over markdown (TipTap). It saves as
// the person types, shows how Arca sorted it as an undoable chip row, and offers a note-bound
// Arca chat in the corner. Arca never edits the text on its own: sorting only links and files,
// and a chat answer goes in only when the person presses Insert.
import { EditorContent, useEditor } from "@tiptap/react";
import type { Editor } from "@tiptap/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MyNote, MyNoteRow, MyNotesData, NoteSorting } from "../../data/myNotes";
import { useNoteAutosave } from "../../data/useMyNotes";
import { locale } from "../../strings/catalog";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { imageFiles, looksLikeMarkdown, noteExtensions, readImage } from "./extensions";
import { NoteChat } from "./NoteChat";
import type { NoteChatAsk } from "./NoteChat";
import { filterSlash, insertMention, menuExtensions, runSlash } from "./slash";
import type { MenuBridge, MenuState, Person } from "./slash";
import { SortChips } from "./SortChips";

export type NoteEditorProps = {
  api: MyNotesData;
  id: string;
  /** The stored note; null for a brand new one. */
  note: MyNote | null;
  people: Person[];
  onRow(row: MyNoteRow): void;
  onDeleted(): void;
  onSorting(sorting: NoteSorting): void;
  onOpenPerson?(id: string): void;
  onOpenEntity?(id: string): void;
  /** Note-bound chat; absent when this build has no chat. */
  ask?: NoteChatAsk;
};

export function NoteEditor(props: NoteEditorProps) {
  const { api, id, note } = props;
  const { t, lang } = useLanguage();
  const [sorting, setSorting] = useState<NoteSorting>(note?.sorting ?? null);
  const autosave = useNoteAutosave(api, id, note?.markdown ?? null, {
    onRow: props.onRow, onDeleted: props.onDeleted,
    onSorting: (next) => { setSorting(next); props.onSorting(next); },
  });
  const [menu, setMenuState] = useState<MenuState>(null);
  const menuRef = useRef<MenuState>(null);
  const setMenu = useCallback((next: MenuState) => { menuRef.current = next; setMenuState(next); }, []);
  const bridge = useRef<MenuBridge | null>(null);
  const editorRef = useRef<Editor | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const [linkAsk, setLinkAsk] = useState<((href: string | null) => void) | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [chatOpen, setChatOpen] = useState(false);
  const peopleRef = useRef(props.people);
  peopleRef.current = props.people;

  const extensions = useMemo(() => [...noteExtensions(t("notePlaceholder")), ...menuExtensions(bridge)], [t]);
  const insertImages = useCallback(async (files: File[], at?: number) => {
    const editor = editorRef.current;
    if (!editor) return;
    for (const file of files) {
      const src = await readImage(file);
      if (!src) { setNotice(t("noteImageTooLarge")); continue; }
      const chain = editor.chain().focus();
      (at === undefined ? chain : chain.setTextSelection(at)).setImage({ src, alt: file.name.replace(/\.[^.]+$/, "") }).run();
    }
  }, [t]);
  const editor = useEditor({
    extensions,
    content: note?.markdown ?? "",
    contentType: "markdown",
    autofocus: "end",
    immediatelyRender: true,
    shouldRerenderOnTransaction: false,
    editorProps: {
      attributes: { class: "note-prose", "aria-label": t("memoryMyNote"), spellcheck: "true" },
      handlePaste(view, event) {
        const images = imageFiles(event.clipboardData?.items);
        if (images.length) { event.preventDefault(); void insertImages(images); return true; }
        const html = event.clipboardData?.getData("text/html") ?? "";
        const text = event.clipboardData?.getData("text/plain") ?? "";
        // Web and Notion pages arrive as HTML, which the schema keeps; a plain markdown paste is parsed as markdown.
        if (!html && text && looksLikeMarkdown(text) && editorRef.current && !view.state.selection.$from.parent.type.spec.code) {
          event.preventDefault();
          editorRef.current.commands.insertContent(text, { contentType: "markdown" });
          return true;
        }
        return false;
      },
      handleDrop(view, event) {
        const images = imageFiles(event.dataTransfer?.files);
        if (!images.length) return false;
        event.preventDefault();
        const at = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
        void insertImages(images, at);
        return true;
      },
      handleClickOn(_view, _pos, _node, _nodePos, event) {
        const anchor = (event.target as HTMLElement | null)?.closest("a[href]");
        const href = anchor?.getAttribute("href") ?? "";
        if (!(event.metaKey || event.altKey) || !href.startsWith("arca://person/")) return false;
        props.onOpenPerson?.(decodeURIComponent(href.slice("arca://person/".length)));
        return true;
      },
    },
    onUpdate: ({ editor: e, transaction }) => {
      if (transaction.docChanged) autosave.change(() => e.getMarkdown());
    },
  }, [id]);
  editorRef.current = editor;

  const today = useCallback(() => new Intl.DateTimeFormat(locale[lang], { dateStyle: "long" }).format(new Date()), [lang]);
  const slashItems = useMemo(() => (menu?.kind === "slash" ? filterSlash(menu.query, t) : []), [menu, t]);
  const mentionItems = useMemo(() => {
    if (menu?.kind !== "mention") return [];
    const q = menu.query.trim().toLowerCase();
    return props.people.filter((p) => !q || p.name.toLowerCase().includes(q)).slice(0, 8);
  }, [menu, props.people]);
  const choose = useCallback((index: number) => {
    const current = menuRef.current;
    const e = editorRef.current;
    if (!current || !e) return;
    if (current.kind === "slash") {
      const item = filterSlash(current.query, t)[index];
      if (!item) return;
      setMenu(null);
      runSlash(e, current.range, item.id, {
        today,
        image: () => fileInput.current?.click(),
        link: () => new Promise((resolve) => setLinkAsk(() => (href: string | null) => { setLinkAsk(null); resolve(href); })),
      });
    } else {
      const q = current.query.trim().toLowerCase();
      const person = peopleRef.current.filter((p) => !q || p.name.toLowerCase().includes(q))[index];
      if (!person) return;
      setMenu(null);
      insertMention(e, current.range, person);
    }
  }, [t, today, setMenu]);
  bridge.current = {
    set: (next) => setMenu(next && menuRef.current && menuRef.current.kind === next.kind ? { ...next, active: Math.min(menuRef.current.active, 50) } : next),
    key: (event) => {
      const current = menuRef.current;
      if (!current) return false;
      const count = current.kind === "slash" ? filterSlash(current.query, t).length
        : peopleRef.current.filter((p) => !current.query.trim() || p.name.toLowerCase().includes(current.query.trim().toLowerCase())).length;
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        if (count === 0) return true;
        const step = event.key === "ArrowDown" ? 1 : count - 1;
        setMenu({ ...current, active: (current.active + step) % count });
        return true;
      }
      if (event.key === "Enter" || event.key === "Tab") {
        if (count === 0) { setMenu(null); return false; }
        choose(current.active);
        return true;
      }
      return false;
    },
  };

  // The chip row comes from the stored note when the daemon finishes sorting in the background.
  useEffect(() => { if (note?.sorting) setSorting(note.sorting); }, [note?.sorting]);
  useEffect(() => { if (!notice) return; const timer = setTimeout(() => setNotice(null), 4000); return () => clearTimeout(timer); }, [notice]);
  useEffect(() => () => { void autosave.flush(); }, [autosave]);

  const undo = useCallback(async () => {
    const { sorting: next } = await api.undoSorting(id);
    setSorting(next);
    props.onSorting(next);
    setNotice(t("noteSortUndone"));
  }, [api, id, props, t]);

  // The selection a question was asked about, so Replace puts the answer back in that place.
  const asked = useRef<{ from: number; to: number } | null>(null);
  const readSelection = useCallback(() => {
    const e = editorRef.current;
    if (!e || e.state.selection.empty) { asked.current = null; return ""; }
    const { from, to } = e.state.selection;
    asked.current = { from, to };
    return e.state.doc.textBetween(from, to, "\n");
  }, []);
  const insertAnswer = useCallback((markdown: string, replace: boolean) => {
    const e = editorRef.current;
    if (!e) return;
    const range = replace && asked.current && asked.current.to <= e.state.doc.content.size ? asked.current : null;
    const chain = e.chain().focus();
    if (range) chain.insertContentAt(range, markdown, { contentType: "markdown" }).run();
    else chain.insertContentAt(e.state.doc.content.size, markdown, { contentType: "markdown" }).run();
    setNotice(t("noteChatInserted"));
  }, [t]);

  const inTable = useEditorFlag(editor, (e) => e.isActive("table"));

  return <div className="note-editor" data-chat={chatOpen || undefined}>
    <div className="note-editor-top">
      <span className="note-save" role="status" data-state={autosave.status}>{autosave.status === "saving" ? t("noteSaving")
        : autosave.status === "saved" ? t("noteSaved") : autosave.status === "failed" ? t("noteSaveFailed") : ""}</span>
    </div>
    <SortChips sorting={sorting} onUndo={undo} onOpenEntity={props.onOpenEntity} />
    <div className="note-canvas">
      <EditorContent editor={editor} className="note-content" />
      {inTable && editor && <TableBar editor={editor} />}
    </div>
    {menu && (menu.kind === "slash" ? <Popup rect={menu.rect} label={t("noteBlocks")}>
      {slashItems.length === 0 ? <p className="note-menu-empty">{t("noteSlashEmpty")}</p>
        : slashItems.map((item, i) => <button key={item.id} type="button" role="option" aria-selected={i === menu.active}
          className="note-menu-item" onMouseDown={(event) => { event.preventDefault(); choose(i); }}>
          <span className="note-menu-glyph" aria-hidden="true">{GLYPHS[item.id]}</span>
          <span className="note-menu-label">{t(item.label)}</span>
          {item.hint && <kbd>{item.hint}</kbd>}
        </button>)}
    </Popup> : <Popup rect={menu.rect} label={t("noteBlockMention")}>
      {mentionItems.length === 0 ? <p className="note-menu-empty">{t("noteMentionEmpty")}</p>
        : mentionItems.map((person, i) => <button key={person.id} type="button" role="option" aria-selected={i === menu.active}
          className="note-menu-item" onMouseDown={(event) => { event.preventDefault(); choose(i); }}>
          <span className="note-menu-glyph note-menu-avatar" aria-hidden="true">{person.name.slice(0, 1)}</span>
          <span className="note-menu-label">{person.name}</span>
        </button>)}
    </Popup>)}
    {linkAsk && <LinkAsk onDone={linkAsk} />}
    <input ref={fileInput} type="file" accept="image/*" hidden onChange={(event) => {
      const files = imageFiles(event.target.files);
      event.target.value = "";
      if (files.length) void insertImages(files);
    }} />
    {notice && <p className="note-notice" role="status">{notice}</p>}
    {props.ask && <NoteChat open={chatOpen} onToggle={setChatOpen} ask={props.ask}
      read={() => editorRef.current?.getMarkdown() ?? ""} selection={readSelection} onInsert={insertAnswer} />}
  </div>;
}

const GLYPHS: Record<string, string> = {
  text: "T", h1: "H1", h2: "H2", h3: "H3", bullet: "•", numbered: "1.", todo: "☐", toggle: "▸", quote: "❝", callout: "!",
  code: "</>", divider: "—", table: "▦", image: "▣", link: "↗", date: "◷", mention: "@",
};

/** Re-renders when a derived editor fact changes (the editor itself does not re-render React). */
function useEditorFlag(editor: Editor | null, read: (e: Editor) => boolean) {
  const [value, setValue] = useState(false);
  const readRef = useRef(read);
  readRef.current = read;
  useEffect(() => {
    if (!editor) return;
    const update = () => setValue(readRef.current(editor));
    update();
    editor.on("transaction", update);
    return () => { editor.off("transaction", update); };
  }, [editor]);
  return value;
}

function Popup({ rect, label, children }: { rect: DOMRect | null; label: string; children: React.ReactNode }) {
  const top = rect ? Math.min(rect.bottom + 6, window.innerHeight - 320) : 120;
  const left = rect ? Math.min(rect.left, window.innerWidth - 280) : 120;
  return <div className="note-menu" role="listbox" aria-label={label} style={{ top, left }}>{children}</div>;
}

function LinkAsk({ onDone }: { onDone(href: string | null): void }) {
  const { t } = useLanguage();
  const [value, setValue] = useState("");
  return <div className="note-link-ask" role="dialog" aria-label={t("noteBlockLink")}>
    <input type="url" autoFocus value={value} placeholder={t("noteLinkPrompt")} aria-label={t("noteLinkPrompt")}
      onChange={(event) => setValue(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter") { event.preventDefault(); onDone(value.trim() || null); }
        if (event.key === "Escape") { event.preventDefault(); onDone(null); }
      }} onBlur={() => onDone(null)} />
  </div>;
}

/** Row and column controls while the caret is in a table. Tab and ⇧Tab move between cells. */
function TableBar({ editor }: { editor: Editor }) {
  const { t } = useLanguage();
  const run = (fn: (e: Editor) => boolean) => () => { fn(editor); };
  const buttons: [StringKey, (e: Editor) => boolean][] = [
    ["noteTableAddRow", (e) => e.chain().focus().addRowAfter().run()],
    ["noteTableRemoveRow", (e) => e.chain().focus().deleteRow().run()],
    ["noteTableAddColumn", (e) => e.chain().focus().addColumnAfter().run()],
    ["noteTableRemoveColumn", (e) => e.chain().focus().deleteColumn().run()],
    ["noteTableDelete", (e) => e.chain().focus().deleteTable().run()],
  ];
  return <div className="note-table-bar" role="toolbar" aria-label={t("noteTable")}>
    {buttons.map(([label, fn]) => <button key={label} type="button" onMouseDown={(event) => event.preventDefault()} onClick={run(fn)}>{t(label)}</button>)}
  </div>;
}
