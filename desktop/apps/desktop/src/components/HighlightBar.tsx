import { selectionToMarkdownSpan } from "@arca/markdown/react";
import { useCallback, useEffect, useState } from "react";
import type { RefObject } from "react";
import { HIGHLIGHT_ACTIONS, brainLabel } from "../data/brain";
import type { BrainLabelKey, HighlightAction, HighlightSelection } from "../data/brain";
import { useLanguage } from "../strings/language";
import "../styles/gestures.css";

const ACTION_LABELS: Record<HighlightAction, BrainLabelKey> = {
  remember: "highlightRemember",
  taste: "highlightTaste",
  execute: "highlightExecute",
};

const BAR_GAP = 8;
const BAR_HEIGHT_ESTIMATE = 40;

// Reads the active DOM selection when it sits inside one message of the
// container. Message hosts carry data-message-id / data-thread-id /
// data-source-revision plus either data-message-text or plain text content;
// offsets are UTF-16 code units into that canonical text and become UTF-8
// bytes at contract build time (buildHighlightRequestFor).
export function readHighlightSelection(container: HTMLElement): HighlightSelection | null {
  const selection = document.getSelection();
  if (!selection || selection.rangeCount === 0 || selection.isCollapsed) return null;
  const range = selection.getRangeAt(0);
  const host = messageHost(range.commonAncestorContainer, container);
  if (!host) return null;
  const text = host.dataset.messageText ?? host.textContent ?? "";
  const markdown = host.querySelector("[data-markdown-root]");
  const span = markdown ? selectionToMarkdownSpan(selection) : null;
  if (markdown && (!span || host.dataset.messageText === undefined)) return null;
  const bytes = span && new TextEncoder().encode(text);
  const decode = new TextDecoder();
  const start = span && bytes ? decode.decode(bytes.subarray(0, span.start)).length : offsetInElement(host, range.startContainer, range.startOffset);
  const end = span && bytes ? decode.decode(bytes.subarray(0, span.end)).length : offsetInElement(host, range.endContainer, range.endOffset);
  if (start === null || end === null || start >= end) return null;
  return {
    threadId: scopedDataset(host, container, "threadId") ?? "",
    messageId: host.dataset.messageId ?? "",
    sourceRevision: scopedDataset(host, container, "sourceRevision") ?? "",
    ...authorOf(host, container),
    text,
    start,
    end,
    quote: text.slice(start, end),
  };
}

function authorOf(host: HTMLElement, container: HTMLElement): { author?: "user" | "assistant" } {
  const role = scopedDataset(host, container, "role");
  return role === "user" || role === "assistant" ? { author: role } : {};
}

function messageHost(node: Node, container: HTMLElement): HTMLElement | null {
  const origin = node.nodeType === Node.TEXT_NODE ? node.parentElement : node instanceof Element ? node : null;
  const host = origin?.closest<HTMLElement>("[data-message-id]") ?? null;
  return host && container.contains(host) ? host : null;
}

function scopedDataset(host: HTMLElement, container: HTMLElement, key: string): string | undefined {
  let current: HTMLElement | null = host;
  while (current && current !== container) {
    const value = current.dataset[key];
    if (value !== undefined) return value;
    current = current.parentElement;
  }
  return undefined;
}

// Walks the text of root until it reaches target; text nodes add their length,
// an element target counts the length of the children before its offset.
function offsetInElement(root: Element, target: Node, boundaryOffset: number): number | null {
  let before = 0;
  let reached = false;
  const visit = (node: Node): void => {
    if (reached) return;
    if (node === target) {
      reached = true;
      if (node.nodeType === Node.TEXT_NODE) {
        before += boundaryOffset;
        return;
      }
      let index = 0;
      for (const child of Array.from(node.childNodes)) {
        if (index >= boundaryOffset) break;
        before += child.textContent?.length ?? 0;
        index += 1;
      }
      return;
    }
    if (node.nodeType === Node.TEXT_NODE) before += node.textContent?.length ?? 0;
    for (const child of Array.from(node.childNodes)) visit(child);
  };
  visit(root);
  return reached ? before : null;
}

function selectionAnchor(): { top: number; left: number } {
  const selection = document.getSelection();
  const range = selection && selection.rangeCount > 0 ? selection.getRangeAt(0) : null;
  // jsdom ranges have no box; real browsers anchor the bar to the selection.
  const rect = range && typeof range.getBoundingClientRect === "function" ? range.getBoundingClientRect() : null;
  if (!rect) return { top: 0, left: 0 };
  const left = rect.left + window.scrollX;
  const above = rect.top + window.scrollY - BAR_GAP - BAR_HEIGHT_ESTIMATE;
  return above >= 0
    ? { top: above, left }
    : { top: rect.bottom + window.scrollY + BAR_GAP, left };
}

// Floating selection bar (📌 Remember · ✨ Taste · ⚡ Execute) rendered as an
// absolute overlay near the selection. The parent positions a relative
// container; the chat keeps message refs on each message host element.
export function HighlightBar({ container, onGesture, onQuote }: {
  container: RefObject<HTMLElement | null>;
  onGesture: (action: HighlightAction, selection: HighlightSelection) => void;
  /** Puts the selected text into the composer as a quote. */
  onQuote?: (quote: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [open, setOpen] = useState<{ selection: HighlightSelection; anchor: { top: number; left: number } } | null>(null);

  const refresh = useCallback(() => {
    const host = container.current;
    const selection = host ? readHighlightSelection(host) : null;
    setOpen(selection ? { selection, anchor: selectionAnchor() } : null);
  }, [container]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(null);
    };
    document.addEventListener("selectionchange", refresh);
    document.addEventListener("mouseup", refresh);
    document.addEventListener("keyup", refresh);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("selectionchange", refresh);
      document.removeEventListener("mouseup", refresh);
      document.removeEventListener("keyup", refresh);
      document.removeEventListener("keydown", onKey);
    };
  }, [refresh]);

  const dispatch = (action: HighlightAction) => {
    if (!open) return;
    onGesture(action, open.selection);
    document.getSelection()?.removeAllRanges();
    setOpen(null);
  };

  if (!open) return null;
  return (
    <div className="gesture-highlight-layer" style={{ top: open.anchor.top, left: open.anchor.left }}>
      <div className="gesture-highlight-bar" role="toolbar" aria-label={brainLabel("highlightBar", lang)}>
        {HIGHLIGHT_ACTIONS.map(({ action, emoji }) => (
          <button key={action} type="button" className="gesture-highlight-action" onClick={() => dispatch(action)}>
            <span className="gesture-emoji" aria-hidden="true">{emoji}</span>
            <span>{brainLabel(ACTION_LABELS[action], lang)}</span>
          </button>
        ))}
        {onQuote && <button type="button" className="gesture-highlight-action" onClick={() => {
          onQuote(open.selection.quote);
          document.getSelection()?.removeAllRanges();
          setOpen(null);
        }}><span className="gesture-emoji" aria-hidden="true">❝</span><span>{t("quoteReply")}</span></button>}
      </div>
    </div>
  );
}
