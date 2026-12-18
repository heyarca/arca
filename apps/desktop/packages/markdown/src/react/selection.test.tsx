// @vitest-environment jsdom
import { createRef } from "react";
import { act, cleanup, render as mount, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  projectVariant, renderedSelectionToMarkdownSpan, renderedSelectionToSpan, spanToRenderedRanges,
  validateMarkdownLink, verifyCanonicalSpan,
} from "../core/index.js";
import type { CanonicalMapping, CanonicalSpan, MarkdownSourceSpan, TextRun } from "../core/index.js";
import {
  captureMarkdownSelection, render, selectionToMarkdownSpan, selectionToSpan, spanToRanges, useMarkdownSelection,
} from "./index.js";
import { fixture, labels } from "./test-fixtures.js";

vi.mock("../core/index.js", { spy: true });

beforeEach(() => {
  vi.mocked(projectVariant).mockImplementation((doc) => ({ kind: "chat", showCodeHeader: true, blocks: doc.blocks }));
});

afterEach(() => {
  document.getSelection()?.removeAllRanges();
  cleanup();
  vi.resetAllMocks();
});

function mappingFor(...runs: TextRun[]): CanonicalMapping {
  let text = "";
  const indexed = runs.map((run) => {
    const start = text.length;
    text += run.text;
    return { run, canonicalUtf16: { start, end: text.length } };
  });
  return { projection: { text, runs: indexed, key: {
    profile: "profile", collection: "collection", thread: "thread", message: "message",
    sourceRevision: "1", projectionVersion: "arca-visible-text-v1",
  } } } as unknown as CanonicalMapping;
}

function runElement(root: HTMLElement, run: TextRun) {
  return root.querySelector(`[data-markdown-run="${run.id}"]`)!;
}

function select(anchorNode: Node, anchorOffset: number, focusNode: Node, focusOffset: number) {
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(anchorNode, anchorOffset, focusNode, focusOffset);
  return selection;
}

it("maps a backward DOM selection from a link to bold across emoji and inline code", () => {
  const f = fixture();
  const bold = f.run("기록");
  const emoji = f.run(" 😀 ");
  const code = f.run("let");
  const link = f.run("목록");
  const leaf = (run: TextRun) => ({ ...f.source(), kind: "text", run } as const);
  const target = { kind: "external", url: "https://example.invalid/list" } as const;
  vi.mocked(validateMarkdownLink).mockReturnValue(target);
  const doc = f.document(f.paragraph(
    { ...f.source(), kind: "strong", children: [leaf(bold)] },
    leaf(emoji), { ...f.source(), kind: "inlineCode", run: code },
    { ...f.source(), kind: "link", target, children: [leaf(link)] },
  ));
  const mapping = mappingFor(bold, emoji, code, link);
  const rootRef = createRef<HTMLDivElement>();
  mount(render(doc, "chat", { labels, onOpenLink: vi.fn(), mapping, rootRef }));
  const { result } = renderHook(() => useMarkdownSelection(mapping));
  const root = rootRef.current!;
  const boldText = runElement(root, bold).firstChild!;
  const linkText = runElement(root, link).firstChild!;
  act(() => {
    select(linkText, 1, boldText, 1);
    document.dispatchEvent(new Event("selectionchange"));
  });
  vi.mocked(renderedSelectionToSpan).mockReturnValue(null);
  expect(result.current).not.toBeNull();
  selectionToSpan(result.current, mapping);
  expect(renderedSelectionToSpan).toHaveBeenLastCalledWith({
    start: { runId: bold.id, offset: 1 }, end: { runId: link.id, offset: 1 },
  }, mapping);
  expect(document.getSelection()?.toString()).toBe("록 😀 let목");

  const emojiText = runElement(root, emoji).firstChild!;
  selectionToSpan(select(emojiText, 1, emojiText, 3), mapping);
  expect(renderedSelectionToSpan).toHaveBeenLastCalledWith({
    start: { runId: emoji.id, offset: 1 }, end: { runId: emoji.id, offset: 3 },
  }, mapping);

  const paragraph = root.querySelector("p")!;
  const selection = select(paragraph, 0, paragraph, paragraph.childNodes.length);
  selectionToSpan(selection, mapping);
  expect(renderedSelectionToSpan).toHaveBeenLastCalledWith({
    start: { runId: bold.id, offset: 0 }, end: { runId: link.id, offset: link.text.length },
  }, mapping);
});

it("maps the second duplicate quote to [14, 20), restores its selection across marking, and resolves it back", () => {
  const f = fixture();
  const firstBold = f.run("기");
  const middle = f.run("억 / 😀 ");
  const secondBold = f.run("기");
  const last = f.run("억");
  const leaf = (run: TextRun) => ({ ...f.source(), kind: "text", run } as const);
  const bold = (run: TextRun) => ({ ...f.source(), kind: "strong", children: [leaf(run)] } as const);
  const doc = f.document(f.paragraph(bold(firstBold), leaf(middle), bold(secondBold), leaf(last)));
  const mapping = mappingFor(firstBold, middle, secondBold, last);
  expect(mapping.projection.text).toBe("기억 / 😀 기억");
  const expectedSpan = { start: 14, end: 20 } as CanonicalSpan;
  const expectedSourceSpan = { start: 20, end: 28 } as MarkdownSourceSpan;
  vi.mocked(renderedSelectionToSpan).mockReturnValue(expectedSpan);
  vi.mocked(renderedSelectionToMarkdownSpan).mockReturnValue(expectedSourceSpan);
  vi.mocked(verifyCanonicalSpan).mockReturnValue(expectedSpan);
  vi.mocked(spanToRenderedRanges).mockReturnValue([
    { runId: secondBold.id, textUtf16: { start: 0, end: 1 } },
    { runId: last.id, textUtf16: { start: 0, end: 1 } },
  ]);

  const rootRef = createRef<HTMLDivElement>();
  const hooks = { labels, mapping, rootRef };
  const { rerender } = mount(render(doc, "chat", hooks));
  const root = rootRef.current!;
  const second = runElement(root, secondBold);
  const tail = runElement(root, last);
  const selection = select(second.firstChild!, 0, tail.firstChild!, 1);
  const input = { start: { runId: secondBold.id, offset: 0 }, end: { runId: last.id, offset: 1 } };
  expect(selection.toString()).toBe("기억");
  expect(selectionToSpan(selection, mapping)).toEqual({ start: 14, end: 20 });
  expect(renderedSelectionToSpan).toHaveBeenCalledExactlyOnceWith(input, mapping);
  expect(selectionToMarkdownSpan(selection, doc)).toBe(expectedSourceSpan);
  expect(renderedSelectionToMarkdownSpan).toHaveBeenCalledExactlyOnceWith(input, doc);
  expect(selectionToSpan(selection, { ...mapping })).toBeNull();

  rerender(render(doc, "chat", { ...hooks, highlights: {
    key: mapping.projection.key, items: [{ ...expectedSpan, quote: "기억" }], label: (count) => `${count} highlight`,
  } }));
  expect(verifyCanonicalSpan).toHaveBeenCalledExactlyOnceWith(14, 20, "기억", mapping);
  expect(runElement(root, firstBold).querySelector("mark")).toBeNull();
  expect(second.querySelector("mark")?.getAttribute("aria-label")).toBe("1 highlight");
  expect(selection.toString()).toBe("기억");
  expect(selectionToSpan(selection, mapping)).toBe(expectedSpan);
  expect(renderedSelectionToSpan).toHaveBeenLastCalledWith(input, mapping);
  const ranges = spanToRanges(expectedSpan, mapping, root);
  expect(ranges?.map((range) => range.toString())).toEqual(["기", "억"]);
  expect(second.contains(ranges?.[0]?.startContainer ?? null)).toBe(true);
  expect(tail.contains(ranges?.[1]?.startContainer ?? null)).toBe(true);

  rerender(render(doc, "chat", { ...hooks, highlights: {
    key: { ...mapping.projection.key, sourceRevision: "2" },
    items: [{ ...expectedSpan, quote: "기억" }], label: (count) => `${count} highlight`,
  } }));
  expect(verifyCanonicalSpan).toHaveBeenCalledTimes(1);
  expect(root.querySelector("mark")).toBeNull();
  expect(selectionToSpan(selection, mapping)).toBe(expectedSpan);
  expect(renderedSelectionToSpan).toHaveBeenLastCalledWith(input, mapping);
});

it("rejects cross-message, unbound, cloned-run, and decorative selections", () => {
  const f = fixture();
  const code = f.run("payload");
  const doc = f.document({ ...f.source(), kind: "code", info: "text", run: code, copyText: "payload" });
  const mapping = mappingFor(code);
  const first = createRef<HTMLDivElement>();
  const second = createRef<HTMLDivElement>();
  const third = createRef<HTMLDivElement>();
  const cloned = f.document({ ...f.source(), kind: "code", info: "text", run: { ...code }, copyText: "payload" });
  mount(<>
    {render(doc, "chat", { labels, mapping, rootRef: first })}
    {render(doc, "chat", { labels, rootRef: second })}
    {render(cloned, "chat", { labels, mapping, rootRef: third })}
  </>);
  const firstText = runElement(first.current!, code).firstChild!;
  const secondText = runElement(second.current!, code).firstChild!;
  const thirdText = runElement(third.current!, code).firstChild!;
  const decoration = first.current!.querySelector("[data-markdown-decoration] span")!.firstChild!;
  expect(captureMarkdownSelection(select(firstText, 0, secondText, 2), mapping)).toBeNull();
  expect(captureMarkdownSelection(select(secondText, 0, secondText, 2), mapping)).toBeNull();
  expect(captureMarkdownSelection(select(thirdText, 0, thirdText, 2), mapping)).toBeNull();
  expect(captureMarkdownSelection(select(decoration, 0, firstText, 2), mapping)).toBeNull();
});

it("renders overlapping stored highlights as accessible slices without altering the text", () => {
  const f = fixture();
  const run = f.run("abcdef");
  const doc = f.document(f.paragraph({ ...f.source(), kind: "text", run }));
  const mapping = mappingFor(run);
  vi.mocked(verifyCanonicalSpan).mockImplementation((start, end) => ({ start, end }) as CanonicalSpan);
  vi.mocked(spanToRenderedRanges).mockImplementation(({ start, end }) => [{ runId: run.id, textUtf16: { start, end } }]);
  const rootRef = createRef<HTMLDivElement>();
  mount(render(doc, "chat", { labels, mapping, rootRef, highlights: {
    key: mapping.projection.key,
    items: [{ start: 1, end: 4, quote: "bcd" }, { start: 3, end: 6, quote: "def" }],
    label: (count) => count === 1 ? "1 highlight" : `${count} highlights`,
  } }));
  const root = rootRef.current!;
  expect(root.textContent).toBe("abcdef");
  expect([...root.querySelectorAll("mark")].map((mark) => [mark.textContent, mark.getAttribute("aria-label")])).toEqual([
    ["bc", "1 highlight"], ["d", "2 highlights"], ["ef", "1 highlight"],
  ]);
});
