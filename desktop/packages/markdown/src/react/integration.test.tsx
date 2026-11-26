// @vitest-environment jsdom
import { act, cleanup, fireEvent, render as mount, renderHook, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import {
  bindCanonical, canonicalProjectionVersion, parse, projectCanonical,
} from "../core/index.js";
import { captureMarkdownSelection, render, selectionToMarkdownSpan, selectionToSpan, spanToRanges, useMarkdownSelection } from "./index.js";
import { labels } from "./test-fixtures.js";

afterEach(cleanup);

function revision(source: string, text: string, sourceRevision: string) {
  const doc = parse(source, { profile: "arca" });
  const key = {
    profile: "profile", collection: "collection", thread: "thread", message: "message",
    sourceRevision, projectionVersion: canonicalProjectionVersion,
  };
  const mapping = bindCanonical(projectCanonical(doc, key), { key, text });
  if (!mapping) throw new Error("The fixture did not bind to its canonical text.");
  return { doc, mapping };
}

function selectText(node: Node, start: number, end: number) {
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(node, start, node, end);
  return selection;
}

it("rejects delayed conversion after the selected revision is replaced even when run IDs collide", () => {
  const first = revision("first", "first", "1");
  const next = revision("other", "other", "2");
  expect(first.mapping.projection.runs[0]?.run.id).toBe(next.mapping.projection.runs[0]?.run.id);
  const view = (updated: typeof first) => render(updated.doc, "chat", { labels, mapping: updated.mapping });
  const { container, rerender } = mount(view(first));
  const hook = renderHook(({ mapping }) => useMarkdownSelection(mapping), { initialProps: first });
  act(() => {
    const text = container.querySelector("[data-markdown-run]")!.firstChild!;
    selectText(text, 0, 5);
    document.dispatchEvent(new Event("selectionchange"));
  });
  const captured = hook.result.current;
  expect(captured).toBeTruthy();
  expect(selectionToSpan(captured, first.mapping)).toEqual({ start: 0, end: 5 });
  expect(selectionToMarkdownSpan(captured, first.doc)).toEqual({ start: 0, end: 5 });
  const oldDomSelection = document.getSelection();
  const renderedRoot = container.firstElementChild;

  rerender(view(next));
  hook.rerender(next);
  expect(container.firstElementChild).not.toBe(renderedRoot);
  expect(hook.result.current).toBeNull();
  expect(selectionToSpan(captured, first.mapping)).toBeNull();
  expect(selectionToSpan(captured, next.mapping)).toBeNull();
  expect(selectionToMarkdownSpan(captured, first.doc)).toBeNull();
  expect(selectionToMarkdownSpan(captured, next.doc)).toBeNull();
  expect(selectionToSpan(oldDomSelection, next.mapping)).toBeNull();
  expect(selectionToMarkdownSpan(oldDomSelection, next.doc)).toBeNull();

  const text = container.querySelector("[data-markdown-run]")!.firstChild!;
  const newSelection = selectText(text, 0, 5);
  expect(selectionToSpan(newSelection, next.mapping)).toEqual({ start: 0, end: 5 });
  expect(selectionToMarkdownSpan(newSelection, next.doc)).toEqual({ start: 0, end: 5 });
});

it("uses real projections to select, mark and inverse-map the second occurrence of a duplicate quote", () => {
  const { doc, mapping } = revision("**기**억 / 😀 **기**억", "기억 / 😀 기억", "1");
  const view = (annotated: boolean) => render(doc, "chat", {
    labels, mapping, ...(annotated ? { highlights: {
      key: mapping.projection.key,
      items: [{ start: 14, end: 20, quote: "기억" }],
      label: () => "Highlight",
    } } : {}),
  });
  const { container, rerender } = mount(view(false));
  const root = container.querySelector<HTMLElement>("[data-markdown-root]")!;
  const [first, second] = root.querySelectorAll("strong [data-markdown-run]");
  const last = root.querySelector("p")!.lastElementChild!;
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(second!.firstChild!, 0, last.firstChild!, 1);
  const capture = captureMarkdownSelection(selection, mapping);
  const span = selectionToSpan(capture, mapping);
  expect(span).toEqual({ start: 14, end: 20 });
  expect(selectionToMarkdownSpan(capture, doc)).toEqual({ start: 20, end: 28 });

  rerender(view(true));
  expect(selection.toString()).toBe("기억");
  expect(selectionToSpan(capture, mapping)).toEqual(span);
  expect(first?.querySelector("mark")).toBeNull();
  expect([second?.querySelector("mark")?.textContent, last.querySelector("mark")?.textContent]).toEqual(["기", "억"]);
  const ranges = spanToRanges(span!, mapping, root);
  expect(ranges?.map((range) => range.toString())).toEqual(["기", "억"]);
  expect(second?.contains(ranges?.[0]?.startContainer ?? null)).toBe(true);
  expect(last.contains(ranges?.[1]?.startContainer ?? null)).toBe(true);
});

it("opens only the real parser's allowed destination and keeps markup inert", () => {
  const url = "https://example.invalid/notes";
  const source = [
    "[Allowed][reference] [Rejected](javascript:alert%281%29) ![Example image](https://example.invalid/image.png)",
    `[reference]: ${url}`,
    '<img src="https://example.invalid/raw.png">',
  ].join("\n\n");
  const onOpenLink = vi.fn();
  const { container } = mount(render(parse(source, { profile: "arca" }), "chat", { labels, onOpenLink }));
  expect(container.querySelector("img, [href], [src]")).toBeNull();
  expect(container.textContent).toContain('<img src="https://example.invalid/raw.png">');
  expect(screen.getByText("Example image")).toBeTruthy();
  expect(screen.getAllByRole("link")).toEqual([screen.getByRole("link", { name: "Allowed" })]);
  expect(onOpenLink).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Rejected"));
  expect(onOpenLink).not.toHaveBeenCalled();
  expect(fireEvent.click(screen.getByRole("link", { name: "Allowed" }))).toBe(false);
  expect(onOpenLink).toHaveBeenCalledExactlyOnceWith(url, "external");
});
