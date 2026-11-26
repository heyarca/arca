import { describe, expect, test } from "vitest";
import {
  bindCanonical, canonicalProjectionVersion, parse, projectCanonical, projectVariant,
  renderedSelectionToMarkdownSpan, renderedSelectionToSpan, spanToRenderedRanges, toPlainText,
  verifyCanonicalSpan,
} from "../src/core/index.js";
import type { ProjectionKey, TextRun } from "../src/core/index.js";

const arca = { profile: "arca" } as const;
const key: ProjectionKey = {
  profile: "account", collection: "collection", thread: "thread", message: "message",
  sourceRevision: "revision", projectionVersion: canonicalProjectionVersion,
};
const selection = (first: TextRun, start: number, last: TextRun, end: number) => ({
  start: { runId: first.id, offset: start }, end: { runId: last.id, offset: end },
});

function setup(source: string) {
  const document = parse(source, arca);
  const projection = projectCanonical(document, key);
  const mapping = bindCanonical(projection, { key, text: projection.text });
  if (!mapping) throw new Error("Expected the synthetic revision to bind.");
  return { document, projection, mapping, runs: projection.runs.map(({ run }) => run) };
}

describe("revision-bound canonical UTF-8 mapping", () => {
  test("uses UTF-8 byte ranges for Korean selections", () => {
    const { projection, mapping, runs: [run] } = setup("안녕 기억 ⚡");
    expect(projection.text).toBe("안녕 기억 ⚡");
    expect(renderedSelectionToSpan(selection(run!, 3, run!, 5), mapping)).toEqual({ start: 7, end: 13 });
  });

  test("the second duplicate quote maps independently across two runs", () => {
    const { document, projection, mapping, runs: [firstStrong, firstTail, secondStrong, secondTail] } = setup("**기**억 / 😀 **기**억");
    expect(projection.text).toBe("기억 / 😀 기억");
    const second = selection(secondStrong!, 0, secondTail!, 1);
    const span = renderedSelectionToSpan(second, mapping)!;
    expect(span).toEqual({ start: 14, end: 20 });
    expect(verifyCanonicalSpan(14, 20, "기억", mapping)).toEqual(span);
    expect(renderedSelectionToMarkdownSpan(second, document)).toEqual({ start: 20, end: 28 });
    expect(spanToRenderedRanges(span, mapping)).toEqual([
      { runId: secondStrong!.id, textUtf16: { start: 0, end: 1 } },
      { runId: secondTail!.id, textUtf16: { start: 0, end: 1 } },
    ]);
    expect(renderedSelectionToSpan(selection(secondTail!, 1, secondStrong!, 0), mapping)).toEqual(span);
    expect(renderedSelectionToSpan(selection(firstStrong!, 0, firstTail!, 1), mapping)).toEqual({ start: 0, end: 6 });
  });

  test("binds only the entire key, exact canonical text and implemented version", () => {
    const { projection, mapping } = setup("**same**");
    for (const field of Object.keys(key) as (keyof ProjectionKey)[]) {
      expect(bindCanonical(projection, { key: { ...key, [field]: "other" }, text: projection.text })).toBeNull();
    }
    expect(bindCanonical(projection, { key, text: `${projection.text} ` })).toBeNull();
    const unknown = { ...projection, key: { ...key, projectionVersion: "unknown" } };
    expect(bindCanonical(unknown, unknown)).toBeNull();
    const other = setup("**same**").projection;
    const otherMapping = bindCanonical(other, other)!;
    const span = verifyCanonicalSpan(0, 4, "same", mapping)!;
    expect(spanToRenderedRanges(span, otherMapping)).toBeNull();
    expect(verifyCanonicalSpan(0, 4, "Same", mapping)).toBeNull();
  });

  test("rejects missing or shifted runs even when key, text and duplicate quote match", () => {
    const { projection } = setup("**hi** hi");
    const first = projection.runs[0]!;
    expect(bindCanonical({ ...projection, runs: [first] }, projection)).toBeNull();
    const shifted = { ...first, canonicalUtf16: { start: 3, end: 5 } };
    expect(bindCanonical({ ...projection, runs: [shifted] }, projection)).toBeNull();
    expect(Object.isFrozen(projection)).toBe(true);
    expect(Object.isFrozen(projection.key)).toBe(true);
    expect(Object.isFrozen(projection.runs)).toBe(true);
    expect(Object.isFrozen(first)).toBe(true);
    expect(Object.isFrozen(first.canonicalUtf16)).toBe(true);
    expect(Object.isFrozen(first.run)).toBe(true);
    expect(Object.isFrozen(first.run.sourceSegments)).toBe(true);
    expect(Object.isFrozen(first.run.sourceSegments[0]!.sourceSpan)).toBe(true);
  });

  test("snaps to full Jamo, NFD and ZWJ graphemes; rejects interior stored offsets", () => {
    const { mapping, runs: [run] } = setup("기 e\u0301 👩‍💻");
    expect(renderedSelectionToSpan(selection(run!, 1, run!, 2), mapping)).toEqual({ start: 0, end: 6 });
    expect(renderedSelectionToSpan(selection(run!, 3, run!, 4), mapping)).toEqual({ start: 7, end: 10 });
    expect(renderedSelectionToSpan(selection(run!, 8, run!, 9), mapping)).toEqual({ start: 11, end: 22 });
    expect(renderedSelectionToSpan(selection(run!, 7, run!, 9), mapping)).toBeNull();
    expect(verifyCanonicalSpan(3, 6, "ᅵ", mapping)).toBeNull();
    expect(verifyCanonicalSpan(7, 9, "e", mapping)).toBeNull();
    expect(verifyCanonicalSpan(11, 15, "👩", mapping)).toBeNull();
  });

  test("spans table cells without treating generated separators as selectable leaves", () => {
    const { projection, mapping, runs } = setup("| A | B |\n| --- | --- |\n| x | y |");
    expect(projection.text).toBe("A\tB\nx\ty");
    const span = renderedSelectionToSpan(selection(runs[0]!, 0, runs[1]!, 1), mapping)!;
    expect(span).toEqual({ start: 0, end: 3 });
    expect(verifyCanonicalSpan(0, 3, "A\tB", mapping)).toEqual(span);
    expect(verifyCanonicalSpan(1, 3, "\tB", mapping)).toBeNull();
    expect(spanToRenderedRanges(span, mapping)?.map(({ runId }) => runId)).toEqual([runs[0]!.id, runs[1]!.id]);
  });
});

describe("authored Markdown source mapping", () => {
  test("distinguishes markup, astral characters, CRLF, decoded entities and escapes", () => {
    const source = "한😀 **기억**\r\na&amp;b \\*";
    const { document, projection, runs: [, strong, tail] } = setup(source);
    expect(document.source).toBe(source);
    expect(projection.text).toBe("한😀 기억\na&b *");
    expect(document.blocks[0]).toMatchObject({ children: [{}, {
      kind: "strong", sourceUtf16: { start: 4, end: 10 }, sourceSpan: { start: 8, end: 18 },
    }, {}] });
    expect(renderedSelectionToMarkdownSpan(selection(strong!, 0, strong!, 2), document)).toEqual({ start: 10, end: 16 });
    expect(renderedSelectionToMarkdownSpan(selection(tail!, 0, tail!, 1), document)).toEqual({ start: 18, end: 20 });
    expect(renderedSelectionToMarkdownSpan(selection(tail!, 2, tail!, 3), document)).toEqual({ start: 21, end: 26 });
    expect(renderedSelectionToMarkdownSpan(selection(tail!, 5, tail!, 6), document)).toEqual({ start: 28, end: 30 });
  });

  test("maps normalized code spaces and exact copy bytes separately from fence syntax", () => {
    const { document, runs: [fence, inline] } = setup("```ts\r\nA\tB\r\n```\r\n\r\n` A\r\nB `");
    expect(document.blocks[0]).toMatchObject({ kind: "code", info: "ts", copyText: "A\tB" });
    expect(fence?.text).toBe("A\tB");
    expect(inline?.text).toBe("A B");
    expect(renderedSelectionToMarkdownSpan(selection(fence!, 1, fence!, 2), document)).toEqual({ start: 8, end: 9 });
    expect(renderedSelectionToMarkdownSpan(selection(inline!, 1, inline!, 2), document)).toEqual({ start: 22, end: 24 });
  });

  test("variants reuse the AST and compact decorations stay outside the search index", () => {
    const doc = parse("3. [x] [Shown](https://example.test/hidden)\n\n```txt\n- verbatim\n```", arca);
    const chat = projectVariant(doc, "chat");
    const wiki = projectVariant(doc, "wiki");
    expect(chat).toMatchObject({ showCodeHeader: true });
    expect(wiki).toMatchObject({ showCodeHeader: false });
    if (chat.kind === "chat" && wiki.kind === "wiki") expect(chat.blocks).toBe(wiki.blocks);
    expect(projectVariant(doc, "compact")).toEqual({ kind: "compact", text: "3. ☑ Shown - verbatim" });
    expect(toPlainText(doc, "search")).toBe("Shown - verbatim");
  });
});
