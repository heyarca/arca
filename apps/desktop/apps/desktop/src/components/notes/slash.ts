// The `/` block menu and the `@` person mention, as TipTap suggestion plugins that hand their
// state to React (NoteEditor renders the popup). Items are plain data so the menu is testable.
import { Extension } from "@tiptap/core";
import type { Editor, Range } from "@tiptap/core";
import { PluginKey } from "@tiptap/pm/state";
import Suggestion from "@tiptap/suggestion";
import type { SuggestionKeyDownProps, SuggestionProps } from "@tiptap/suggestion";
import type { StringKey } from "../../strings/catalog";

export type SlashId = "text" | "h1" | "h2" | "h3" | "bullet" | "numbered" | "todo" | "toggle" | "quote" | "callout"
  | "code" | "divider" | "table" | "image" | "link" | "date" | "mention";

export type SlashItem = { id: SlashId; label: StringKey; hint: string; keywords: string[] };

export const SLASH_ITEMS: readonly SlashItem[] = [
  { id: "text", label: "noteBlockText", hint: "", keywords: ["text", "paragraph", "plain", "텍스트", "본문"] },
  { id: "h1", label: "noteBlockH1", hint: "#", keywords: ["heading", "h1", "title", "제목"] },
  { id: "h2", label: "noteBlockH2", hint: "##", keywords: ["heading", "h2", "subtitle", "제목"] },
  { id: "h3", label: "noteBlockH3", hint: "###", keywords: ["heading", "h3", "제목"] },
  { id: "bullet", label: "noteBlockBullet", hint: "-", keywords: ["bullet", "list", "unordered", "목록", "글머리"] },
  { id: "numbered", label: "noteBlockNumbered", hint: "1.", keywords: ["numbered", "ordered", "list", "번호", "목록"] },
  { id: "todo", label: "noteBlockTodo", hint: "[ ]", keywords: ["todo", "task", "check", "checkbox", "할일", "할 일", "체크"] },
  { id: "toggle", label: "noteBlockToggle", hint: "", keywords: ["toggle", "collapse", "details", "fold", "토글", "접기"] },
  { id: "quote", label: "noteBlockQuote", hint: ">", keywords: ["quote", "blockquote", "인용"] },
  { id: "callout", label: "noteBlockCallout", hint: "", keywords: ["callout", "note", "tip", "info", "콜아웃", "강조"] },
  { id: "code", label: "noteBlockCode", hint: "```", keywords: ["code", "snippet", "코드"] },
  { id: "divider", label: "noteBlockDivider", hint: "---", keywords: ["divider", "line", "rule", "hr", "구분선", "선"] },
  { id: "table", label: "noteBlockTable", hint: "", keywords: ["table", "grid", "표", "테이블"] },
  { id: "image", label: "noteBlockImage", hint: "", keywords: ["image", "picture", "photo", "img", "이미지", "사진"] },
  { id: "link", label: "noteBlockLink", hint: "", keywords: ["link", "url", "링크"] },
  { id: "date", label: "noteBlockDate", hint: "", keywords: ["date", "today", "날짜", "오늘"] },
  { id: "mention", label: "noteBlockMention", hint: "@", keywords: ["mention", "person", "people", "@", "사람", "언급"] },
];

/** Items whose label or keywords start with (or contain) the query, best matches first. */
export function filterSlash(query: string, label: (key: StringKey) => string): SlashItem[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...SLASH_ITEMS];
  const score = (item: SlashItem) => {
    const words = [label(item.label).toLowerCase(), item.id, ...item.keywords];
    if (words.some((w) => w.startsWith(q))) return 2;
    if (words.some((w) => w.includes(q))) return 1;
    return 0;
  };
  return SLASH_ITEMS.map((item) => ({ item, s: score(item) })).filter((r) => r.s > 0).sort((a, b) => b.s - a.s).map((r) => r.item);
}

export type Asks = {
  /** The link block asks for a URL; null when the person cancels. */
  link(): Promise<string | null>;
  /** The image block opens a file picker; the editor handles the file. */
  image(): void;
  /** Today's date in the person's language. */
  today(): string;
};

/** Run one block command over the `/query` range. */
export function runSlash(editor: Editor, range: Range, id: SlashId, asks: Asks): void {
  const chain = editor.chain().focus().deleteRange(range);
  switch (id) {
    case "text": chain.setParagraph().run(); return;
    case "h1": case "h2": case "h3": chain.setNode("heading", { level: Number(id[1]) }).run(); return;
    case "bullet": chain.toggleBulletList().run(); return;
    case "numbered": chain.toggleOrderedList().run(); return;
    case "todo": chain.toggleTaskList().run(); return;
    case "toggle": chain.setDetails().run(); return;
    case "quote": chain.toggleBlockquote().run(); return;
    case "callout": chain.insertContent({ type: "callout", attrs: { tone: "note" }, content: [{ type: "paragraph" }] }).run(); return;
    case "code": chain.toggleCodeBlock().run(); return;
    case "divider": chain.setHorizontalRule().run(); return;
    case "table": chain.insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run(); return;
    case "date": chain.insertContent(asks.today() + " ").run(); return;
    case "mention": chain.insertContent("@").run(); return;
    case "image": chain.run(); asks.image(); return;
    case "link": {
      chain.run();
      void asks.link().then((href) => {
        if (!href || !/^(https?:\/\/|mailto:)/i.test(href)) return;
        editor.chain().focus().insertContent({ type: "text", text: href, marks: [{ type: "link", attrs: { href } }] }).insertContent(" ").run();
      });
      return;
    }
  }
}

export type Person = { id: string; name: string };

/** What the popup shows: one open suggestion at a time. */
export type MenuState = {
  kind: "slash" | "mention";
  query: string;
  range: Range;
  rect: DOMRect | null;
  active: number;
} | null;

export type MenuBridge = {
  set(next: MenuState): void;
  /** Arrow keys and Return while the menu is open; true when handled. */
  key(event: KeyboardEvent): boolean;
};

function suggestion(name: "slash" | "mention", char: string, bridge: { current: MenuBridge | null }) {
  return Extension.create({
    name: `${name}Menu`,
    addProseMirrorPlugins() {
      const update = (props: SuggestionProps) => bridge.current?.set({
        kind: name, query: props.query, range: props.range, rect: props.clientRect?.() ?? null, active: 0,
      });
      return [Suggestion({
        pluginKey: new PluginKey(`${name}Menu`),
        editor: this.editor,
        char,
        allowSpaces: name === "mention",
        startOfLine: false,
        items: () => [],
        allow: ({ state, range }) => {
          const $from = state.doc.resolve(range.from);
          return !$from.parent.type.spec.code;
        },
        render: () => ({
          onStart: update,
          onUpdate: update,
          onExit: () => bridge.current?.set(null),
          onKeyDown: ({ event }: SuggestionKeyDownProps) => {
            if (event.key === "Escape") { bridge.current?.set(null); return true; }
            return bridge.current?.key(event) ?? false;
          },
        }),
      })];
    },
  });
}

export function menuExtensions(bridge: { current: MenuBridge | null }) {
  return [suggestion("slash", "/", bridge), suggestion("mention", "@", bridge)];
}

/** A person from memory as an inline link the markdown keeps: `[@Name](arca://person/<id>)`. */
export function insertMention(editor: Editor, range: Range, person: Person): void {
  editor.chain().focus().deleteRange(range).insertContent([
    { type: "text", text: `@${person.name}`, marks: [{ type: "link", attrs: { href: `arca://person/${encodeURIComponent(person.id)}` } }] },
    { type: "text", text: " " },
  ]).run();
}
