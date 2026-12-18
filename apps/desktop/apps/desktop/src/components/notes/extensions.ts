// The note editor's schema: TipTap (ProseMirror) with markdown as the stored form. Everything a
// note can hold reads and writes as portable markdown: GitHub-style task lists and tables,
// `<details><summary>` for toggles (GitHub and Obsidian render it), `> [!NOTE]` alerts for
// callouts, `[@Name](arca://person/<id>)` for a person from memory, data-URL images.
import { Extension, InputRule, Node, mergeAttributes } from "@tiptap/core";
import type { AnyExtension, JSONContent, MarkdownToken } from "@tiptap/core";
import { Details, DetailsContent, DetailsSummary } from "@tiptap/extension-details";
import { Image } from "@tiptap/extension-image";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Placeholder } from "@tiptap/extensions";
import { Markdown } from "@tiptap/markdown";
import { NodeSelection, Plugin, PluginKey } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";
import StarterKit from "@tiptap/starter-kit";

type Tokens = { blockTokens(src: string): MarkdownToken[]; inlineTokens(src: string): MarkdownToken[] };

/** Block tokens with their inline children filled, the way TipTap's own block specs do it. */
function blocks(lexer: Tokens, src: string): MarkdownToken[] {
  const tokens = lexer.blockTokens(src);
  for (const token of tokens) if (token.text && (!token.tokens || token.tokens.length === 0)) token.tokens = lexer.inlineTokens(token.text);
  return tokens;
}

/** `<details><summary>…</summary> … </details>`, nested toggles included. */
const Toggle = Details.extend({
  markdownTokenizer: {
    name: "details",
    level: "block",
    start: (src: string) => src.search(/^<details[\s>]/m),
    tokenize(src: string, _tokens: MarkdownToken[], lexer: Tokens) {
      const head = /^<details( open)?>[ \t]*\n?[ \t]*<summary>([\s\S]*?)<\/summary>[ \t]*\n?/.exec(src);
      if (!head) return undefined;
      const tag = /<(\/?)details[\s>]/g;
      tag.lastIndex = head[0].length;
      let depth = 1;
      for (let m = tag.exec(src); m; m = tag.exec(src)) {
        depth += m[1] ? -1 : 1;
        if (depth > 0) continue;
        const inner = src.slice(head[0].length, m.index);
        const end = src.indexOf(">", m.index) + 1;
        const raw = src.slice(0, end) + (/^[ \t]*\n/.exec(src.slice(end))?.[0] ?? "");
        return { type: "details", raw, open: Boolean(head[1]), summary: head[2]!.trim(), tokens: blocks(lexer, inner) } as MarkdownToken;
      }
      return undefined;
    },
  },
  parseMarkdown(token, h) {
    const summary = h.tokenizeInline ? h.parseInline(h.tokenizeInline(String(token.summary ?? ""))) : [h.createTextNode(String(token.summary ?? ""))];
    const body = h.parseChildren(token.tokens ?? []);
    return h.createNode("details", { open: token.open }, [
      h.createNode("detailsSummary", {}, summary.filter((n) => n.type !== "text" || n.text)),
      h.createNode("detailsContent", {}, body.length ? body : [h.createNode("paragraph", {}, [])]),
    ]);
  },
  renderMarkdown(node, h) {
    const [summary, content] = node.content ?? [];
    const title = h.renderChildren(summary?.content ?? []).trim();
    const body = h.renderChildren(content?.content ?? [], "\n\n").trim();
    return `<details${node.attrs?.open ? " open" : ""}>\n<summary>${title}</summary>\n\n${body}\n\n</details>`;
  },
}).configure({ persist: true, HTMLAttributes: { class: "note-toggle" } });

export const CALLOUT_TONES = ["note", "tip", "important", "warning", "caution"] as const;
export type CalloutTone = typeof CALLOUT_TONES[number];

/** A callout: GitHub's `> [!NOTE]` alert, which Obsidian also reads. */
export const Callout = Node.create({
  name: "callout",
  group: "block",
  content: "block+",
  defining: true,
  addAttributes() {
    return { tone: { default: "note", parseHTML: (el) => el.getAttribute("data-tone") ?? "note", renderHTML: (a) => ({ "data-tone": a.tone }) } };
  },
  parseHTML() { return [{ tag: "aside[data-callout]" }]; },
  renderHTML({ HTMLAttributes }) { return ["aside", mergeAttributes(HTMLAttributes, { "data-callout": "", class: "note-callout" }), 0]; },
  markdownTokenizer: {
    name: "callout",
    level: "block",
    start: (src: string) => src.search(/^> ?\[!(note|tip|important|warning|caution)\]/im),
    tokenize(src: string, _tokens: MarkdownToken[], lexer: Tokens) {
      const head = /^> ?\[!(note|tip|important|warning|caution)\][^\n]*(?:\n|$)/i.exec(src);
      if (!head) return undefined;
      const lines: string[] = [];
      let at = head[0].length;
      for (;;) {
        const line = /^>[^\n]*(?:\n|$)/.exec(src.slice(at));
        if (!line) break;
        lines.push(line[0].replace(/^> ?/, ""));
        at += line[0].length;
      }
      return { type: "callout", raw: src.slice(0, at), tone: head[1]!.toLowerCase(), tokens: blocks(lexer, lines.join("")) } as MarkdownToken;
    },
  },
  parseMarkdown(token, h) {
    const body = h.parseChildren(token.tokens ?? []);
    return h.createNode("callout", { tone: token.tone }, body.length ? body : [h.createNode("paragraph", {}, [])]);
  },
  renderMarkdown(node, h) {
    const body = h.renderChildren(node.content ?? [], "\n\n").trim();
    const quoted = body.split("\n").map((l) => (l ? `> ${l}` : ">")).join("\n");
    return `> [!${String(node.attrs?.tone ?? "note").toUpperCase()}]\n${quoted}`;
  },
});

/** Typing `[label](https://…)` turns into a link as the closing parenthesis lands. */
const MarkdownLinks = Extension.create({
  name: "markdownLinks",
  addInputRules() {
    return [new InputRule({
      find: /\[([^\]]+)\]\(((?:https?:\/\/|mailto:)[^\s)]+)\)$/,
      handler: ({ state, range, match }) => {
        const link = state.schema.marks.link;
        if (!link) return null;
        state.tr.replaceWith(range.from, range.to, state.schema.text(match[1]!, [link.create({ href: match[2] })]));
        state.tr.removeStoredMark(link);
      },
    })];
  },
});

/** ⌘I is "new note" app-wide (App.tsx), so the editor never claims it for italic. */
const FreeCommandI = Extension.create({
  name: "freeCommandI",
  priority: 1000,
  addKeyboardShortcuts() { return { "Mod-i": () => true }; },
});

export const blockHandleKey = new PluginKey<{ pos: number | null }>("noteBlockHandle");

/**
 * A drag handle beside the top-level block under the pointer. Dragging it moves the block (the
 * view's own drag-and-drop, given a node selection), clicking it selects the block.
 */
const BlockHandle = Extension.create({
  name: "blockHandle",
  addProseMirrorPlugins() {
    let handle: HTMLButtonElement | null = null;
    let current: number | null = null;
    const place = (view: EditorView, pos: number | null) => {
      if (!handle) return;
      current = pos;
      if (pos === null) { handle.hidden = true; return; }
      const dom = view.nodeDOM(pos);
      if (!(dom instanceof HTMLElement)) { handle.hidden = true; return; }
      const box = view.dom.getBoundingClientRect();
      const row = dom.getBoundingClientRect();
      handle.hidden = false;
      handle.style.top = `${row.top - box.top + Math.min(row.height, 28) / 2 - 11}px`;
    };
    return [new Plugin({
      key: blockHandleKey,
      view(view) {
        handle = document.createElement("button");
        handle.type = "button";
        handle.className = "note-block-handle";
        handle.draggable = true;
        handle.hidden = true;
        handle.tabIndex = -1;
        handle.setAttribute("aria-hidden", "true");
        handle.textContent = "⋮⋮";
        handle.addEventListener("mousedown", (event) => {
          if (current === null) return;
          event.stopPropagation();
          view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, current)));
        });
        handle.addEventListener("dragstart", (event) => {
          if (current === null || !event.dataTransfer) return;
          const selection = NodeSelection.create(view.state.doc, current);
          view.dispatch(view.state.tr.setSelection(selection));
          const slice = selection.content();
          const dom = view.nodeDOM(current);
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", selection.node.textContent);
          if (dom instanceof HTMLElement) event.dataTransfer.setDragImage(dom, 0, 0);
          view.dragging = { slice, move: true };
        });
        view.dom.parentElement?.append(handle);
        return { destroy: () => { handle?.remove(); handle = null; } };
      },
      props: {
        handleDOMEvents: {
          mousemove(view, event) {
            const found = view.posAtCoords({ left: Math.min(event.clientX + 40, view.dom.getBoundingClientRect().right - 4), top: event.clientY });
            if (!found) return false;
            const $pos = view.state.doc.resolve(found.pos);
            place(view, $pos.depth > 0 ? $pos.before(1) : found.inside >= 0 ? found.inside : null);
            return false;
          },
          mouseleave(_view, event) {
            if (event.relatedTarget !== handle) place(_view, null);
            return false;
          },
        },
      },
    })];
  },
});

/** Pasted or dropped image files become inline images (data URLs keep the note one portable file). */
export function imageFiles(list: FileList | DataTransferItemList | null | undefined): File[] {
  const files: File[] = [];
  const items: ArrayLike<File | DataTransferItem> = list ?? [];
  for (const item of Array.from(items)) {
    const file = item instanceof File ? item : item.kind === "file" ? item.getAsFile() : null;
    if (file && file.type.startsWith("image/")) files.push(file);
  }
  return files;
}
export const MAX_IMAGE_BYTES = 3 * 1024 * 1024;
export function readImage(file: File): Promise<string | null> {
  if (file.size > MAX_IMAGE_BYTES) return Promise.resolve(null);
  return new Promise((resolve) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : null);
    reader.onerror = () => resolve(null);
    reader.readAsDataURL(file);
  });
}

/** Plain-text paste that reads as markdown (a list, a heading, a table) keeps its structure. */
export function looksLikeMarkdown(text: string): boolean {
  return /^(#{1,6} |[-*+] |\d+\. |> |```|\|.*\|$|- \[[ x]\] )/m.test(text) || /\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\)/.test(text);
}

export function noteExtensions(placeholder: string, extra: AnyExtension[] = []): AnyExtension[] {
  return [
    FreeCommandI,
    StarterKit.configure({
      link: { openOnClick: false, autolink: true, protocols: ["arca"], HTMLAttributes: { rel: "noopener noreferrer", target: null } },
      heading: { levels: [1, 2, 3] },
      trailingNode: {},
    }),
    TaskList,
    TaskItem.configure({ nested: true }),
    TableKit.configure({ table: { resizable: false } }),
    Toggle,
    DetailsSummary,
    DetailsContent,
    Callout,
    Image.configure({ allowBase64: true, inline: false }),
    MarkdownLinks,
    BlockHandle,
    Placeholder.configure({
      placeholder: ({ node, pos }) => (pos === 0 && node.type.name === "paragraph" ? placeholder : node.type.name === "detailsSummary" ? "" : ""),
      showOnlyCurrent: true,
    }),
    Markdown.configure({ indentation: { style: "space", size: 2 } }),
    ...extra,
  ];
}

export type { JSONContent };
