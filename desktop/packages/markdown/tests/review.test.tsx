// @vitest-environment jsdom
import { cleanup, fireEvent, render as mount, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { bindCanonical, canonicalProjectionVersion, parse, projectCanonical, renderedSelectionToMarkdownSpan } from "../src/core/index.js";
import { render, selectionToMarkdownSpan, selectionToSpan } from "../src/react/index.js";
import type { ProjectionKey } from "../src/core/index.js";
import type { RenderLabels } from "../src/react/index.js";

const labels: RenderLabels = {
  copy: "Copy", code: "Code", table: "Table", checkedTask: "Checked", uncheckedTask: "Unchecked",
};
const arca = { profile: "arca" } as const;
const key: ProjectionKey = {
  profile: "account", collection: "collection", thread: "thread", message: "message",
  sourceRevision: "revision", projectionVersion: canonicalProjectionVersion,
};

afterEach(cleanup);

test("copies exact code in indented root and nested fences without copying container markers", () => {
  const source = "  ```js\n  let a = 1\nless\n    more\n  ```\n\n- Parent\n\n    ```js\n     nested()\n  outdent()\n    ```";
  const onCopyCode = vi.fn();
  const document = parse(source, arca);
  const { container } = mount(render(document, "chat", { labels, onCopyCode }));
  const payloads = ["  let a = 1\nless\n    more", "   nested()\noutdent()"];
  expect(Array.from(container.querySelectorAll("pre code"), (code) => code.textContent)).toEqual(payloads);
  expect(onCopyCode).not.toHaveBeenCalled();
  for (const button of screen.getAllByRole("button", { name: labels.copy })) fireEvent.click(button);
  expect(onCopyCode.mock.calls).toEqual(payloads.map((payload) => [payload]));
  const nested = projectCanonical(document, key).runs.find(({ run }) => run.text === payloads[1])!.run;
  const newline = nested.text.indexOf("\n");
  const newlineInSource = source.indexOf("\n", source.indexOf("nested()"));
  expect(renderedSelectionToMarkdownSpan({
    start: { runId: nested.id, offset: newline }, end: { runId: nested.id, offset: newline + 1 },
  }, document)).toEqual({ start: newlineInSource, end: newlineInSource + 1 });
});

test("indented code interrupts Arca prose without creating links or emphasis", () => {
  const payload = "    [literal](https://example.test) *not emphasis*";
  const source = `Read this:\n${payload}`;
  const onCopyCode = vi.fn();
  const onOpenLink = vi.fn();
  const { container } = mount(render(parse(source, arca), "chat", { labels, onCopyCode, onOpenLink }));
  expect(container.querySelector("p")?.textContent).toBe("Read this:");
  expect(container.querySelector("pre code")?.textContent).toBe(payload);
  expect(screen.queryByRole("link")).toBeNull();
  expect(container.querySelector("em")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.copy }));
  expect(onCopyCode).toHaveBeenCalledExactlyOnceWith(payload);
  expect(onOpenLink).not.toHaveBeenCalled();
  expect(parse(source, { profile: "gfm" }).blocks.map(({ kind }) => kind)).toEqual(["paragraph"]);
});

test.each([
  { source: "e\u0301", selector: "p [data-markdown-run]", offset: 1, sourceEnd: 3 },
  { source: "**e**&#x301;", selector: "p > [data-markdown-run]", offset: 0, sourceEnd: 12 },
])("source and canonical DOM spans agree on grapheme bounds ($source)", ({ source, selector, offset, sourceEnd }) => {
  const document = parse(source, arca);
  const projection = projectCanonical(document, key);
  const mapping = bindCanonical(projection, { key, text: "e\u0301" })!;
  const { container } = mount(render(document, "chat", { labels, mapping }));
  const node = container.querySelector(selector)?.firstChild;
  if (!node) throw new Error("Missing rendered selection text.");
  const selection = window.getSelection()!;
  const range = window.document.createRange();
  range.setStart(node, offset);
  range.setEnd(node, offset + 1);
  selection.removeAllRanges();
  selection.addRange(range);
  expect(selectionToSpan(selection, mapping)).toEqual({ start: 0, end: 3 });
  expect(selectionToMarkdownSpan(selection, document)).toEqual({ start: source.startsWith("**") ? 2 : 0, end: sourceEnd });
});
