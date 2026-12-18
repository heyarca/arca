import { useEffect, useState } from "react";
import { renderedSelectionToMarkdownSpan, renderedSelectionToSpan, spanToRenderedRanges } from "../core/index.js";
import type {
  CanonicalMapping, CanonicalSpan, MarkdownDocument, MarkdownSourceSpan, RenderedSelection, TextRun,
} from "../core/index.js";
import type { MarkdownSelection } from "./types.js";

export const mountedRoots = new WeakMap<Element, {
  readonly document: MarkdownDocument;
  readonly mapping: CanonicalMapping | undefined;
}>();
export const mountedRuns = new WeakMap<Element, TextRun>();

interface Point {
  readonly element: Element;
  readonly run: TextRun;
  readonly offset: number;
}

const rootSelector = "[data-markdown-root]";
const runSelector = "[data-markdown-run]";
const decorationSelector = "[data-markdown-decoration]";

function elementOf(node: Node): Element | null {
  return node.nodeType === Node.ELEMENT_NODE ? node as Element : node.parentElement;
}

function edgeRun(node: Node, forward: boolean): Point | null {
  if (node.nodeType !== Node.ELEMENT_NODE) return null;
  const element = node as Element;
  if (element.matches(`${rootSelector}, ${decorationSelector}`)) return null;
  const run = mountedRuns.get(element);
  if (run?.text) return { element, run, offset: forward ? 0 : run.text.length };

  for (let child = forward ? node.firstChild : node.lastChild; child;
    child = forward ? child.nextSibling : child.previousSibling) {
    const point = edgeRun(child, forward);
    if (point) return point;
  }
  return null;
}

function resolvePoint(root: Element, node: Node, offset: number, forward: boolean): Point | null {
  const element = elementOf(node);
  if (element?.closest(decorationSelector)) return null;
  const enclosingRun = element?.closest(runSelector);
  if (enclosingRun) {
    const run = mountedRuns.get(enclosingRun);
    if (!run) return null;
    const prefix = root.ownerDocument.createRange();
    prefix.selectNodeContents(enclosingRun);
    prefix.setEnd(node, offset);
    return { element: enclosingRun, run, offset: prefix.toString().length };
  }

  if (node.nodeType !== Node.ELEMENT_NODE) return null;
  // Element offsets count children. Follow the selection inward to a text run.
  let parent: Node | null = node;
  let child: Node | null = node.childNodes.item(forward ? offset : offset - 1);
  while (parent) {
    for (; child; child = forward ? child.nextSibling : child.previousSibling) {
      const point = edgeRun(child, forward);
      if (point) return point;
    }
    if (parent === root) return null;
    child = forward ? parent.nextSibling : parent.previousSibling;
    parent = parent.parentNode;
  }
  return null;
}

function resolveSelection(selection: Selection | null) {
  if (!selection || selection.rangeCount !== 1 || selection.isCollapsed) return null;
  const range = selection.getRangeAt(0);
  const root = elementOf(range.startContainer)?.closest(rootSelector);
  if (!root || elementOf(range.endContainer)?.closest(rootSelector) !== root) return null;
  const mounted = mountedRoots.get(root);
  if (!mounted) return null;
  const start = resolvePoint(root, range.startContainer, range.startOffset, true);
  const end = resolvePoint(root, range.endContainer, range.endOffset, false);
  if (!start || !end) return null;
  if (start.element === end.element ? start.offset >= end.offset :
    !(start.element.compareDocumentPosition(end.element) & Node.DOCUMENT_POSITION_FOLLOWING)) return null;
  return {
    root, mounted, start, end,
    rendered: {
      start: { runId: start.run.id, offset: start.offset },
      end: { runId: end.run.id, offset: end.offset },
    },
  };
}

type ResolvedSelection = NonNullable<ReturnType<typeof resolveSelection>>;
const captures = new WeakMap<MarkdownSelection, ResolvedSelection>();

function resolveInput(selection: Selection | MarkdownSelection | null): ResolvedSelection | null {
  if (!selection) return null;
  if ("getRangeAt" in selection) return resolveSelection(selection);
  const captured = captures.get(selection);
  return captured && mountedRoots.get(captured.root) === captured.mounted ? captured : null;
}

function mappedSelection(resolved: ResolvedSelection | null, mapping: CanonicalMapping): RenderedSelection | null {
  if (resolved?.mounted.mapping !== mapping) return null;
  const { runs } = mapping.projection;
  if (!runs.some(({ run }) => run === resolved.start.run) || !runs.some(({ run }) => run === resolved.end.run)) return null;
  return resolved.rendered;
}

/** Capture now for delayed conversion; a live DOM Selection changes as the user selects. */
export function captureMarkdownSelection(
  selection: Selection | null, mapping: CanonicalMapping,
): MarkdownSelection | null {
  const resolved = resolveSelection(selection);
  if (!resolved || !mappedSelection(resolved, mapping)) return null;
  const capture = Object.freeze({}) as MarkdownSelection;
  captures.set(capture, resolved);
  return capture;
}

/** Convert a live selection immediately or a capture while its originating revision is mounted. */
export function selectionToSpan(
  selection: Selection | MarkdownSelection | null, mapping: CanonicalMapping,
): CanonicalSpan | null {
  const rendered = mappedSelection(resolveInput(selection), mapping);
  return rendered ? renderedSelectionToSpan(rendered, mapping) : null;
}

export function selectionToMarkdownSpan(
  selection: Selection | MarkdownSelection | null, document?: MarkdownDocument,
): MarkdownSourceSpan | null {
  const resolved = resolveInput(selection);
  return resolved && (!document || resolved.mounted.document === document)
    ? renderedSelectionToMarkdownSpan(resolved.rendered, resolved.mounted.document) : null;
}

function domPoint(element: Element, offset: number) {
  const walker = element.ownerDocument.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    if (offset <= node.length) return { node, offset };
    offset -= node.length;
  }
  return null;
}

export function captureSelection(root: HTMLElement, mapping: CanonicalMapping) {
  const selection = root.ownerDocument.getSelection();
  if (!selection?.anchorNode || !root.contains(selection.anchorNode)) return null;
  const resolved = resolveSelection(selection);
  if (resolved?.mounted.mapping !== mapping) return null;
  const range = selection.getRangeAt(0);
  const backwards = selection.anchorNode === range.endContainer && selection.anchorOffset === range.endOffset;
  return { ...resolved, backwards };
}

export function restoreSelection(root: HTMLElement, snapshot: NonNullable<ReturnType<typeof captureSelection>>) {
  const selection = root.ownerDocument.getSelection();
  if (!selection || mountedRoots.get(root) !== snapshot.mounted ||
      !root.contains(snapshot.start.element) || !root.contains(snapshot.end.element)) return;
  const current = resolveSelection(selection);
  if (current?.start.element === snapshot.start.element && current.end.element === snapshot.end.element &&
      current.start.offset === snapshot.start.offset && current.end.offset === snapshot.end.offset) return;

  const start = domPoint(snapshot.start.element, snapshot.start.offset);
  const end = domPoint(snapshot.end.element, snapshot.end.offset);
  if (!start || !end) return;
  const [anchor, focus] = snapshot.backwards ? [end, start] : [start, end];
  selection.setBaseAndExtent(anchor.node, anchor.offset, focus.node, focus.offset);
}

/** The root disambiguates multiple mounted views of the same revision. */
export function spanToRanges(span: CanonicalSpan, mapping: CanonicalMapping, root: HTMLElement): readonly Range[] | null {
  if (mountedRoots.get(root)?.mapping !== mapping) return null;
  const slices = spanToRenderedRanges(span, mapping);
  if (!slices) return null;

  const byId = new Map<string, Element>();
  const expectedRuns = new Map(mapping.projection.runs.map(({ run }) => [run.id, run]));
  for (const element of root.querySelectorAll(runSelector)) {
    const run = mountedRuns.get(element);
    if (run && expectedRuns.get(run.id) === run) byId.set(run.id, element);
  }

  const ranges: Range[] = [];
  for (const { runId, textUtf16 } of slices) {
    const element = byId.get(runId);
    if (!element) return null;
    const start = domPoint(element, textUtf16.start);
    const end = domPoint(element, textUtf16.end);
    if (!start || !end) return null;
    const range = element.ownerDocument.createRange();
    range.setStart(start.node, start.offset);
    range.setEnd(end.node, end.offset);
    ranges.push(range);
  }
  return ranges;
}

export function useMarkdownSelection(mapping?: CanonicalMapping): MarkdownSelection | null {
  const [state, setState] = useState<{ mapping: CanonicalMapping; selection: MarkdownSelection | null }>();
  useEffect(() => {
    if (!mapping) return;
    const update = () => setState({ mapping, selection: captureMarkdownSelection(document.getSelection(), mapping) });
    document.addEventListener("selectionchange", update);
    update();
    return () => document.removeEventListener("selectionchange", update);
  }, [mapping]);
  return state?.mapping === mapping ? state?.selection ?? null : null;
}
