import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { canonicalProjectionVersion, parse, projectCanonical, toPlainText } from "../src/core/index.js";

// CommonMark 0.31.2: https://spec.commonmark.org/0.31.2/
// GitHub Flavored Markdown 0.29-gfm: https://github.github.com/gfm/
// Assert grammar/visible semantics rather than the specification's HTML output.
const gfm = { profile: "gfm" } as const;

interface SpecExample {
  example: number;
  markdown: string;
  blocks: readonly string[];
  text: string;
}
const specExamples = JSON.parse(readFileSync(new URL("spec/commonmark-0.31.2.json", import.meta.url), "utf8")) as SpecExample[];

describe("CommonMark 0.31.2 subset", () => {
  test.each(specExamples)("upstream example $example", ({ markdown, blocks, text }) => {
    const document = parse(markdown, gfm);
    expect(document.blocks.map(({ kind }) => kind)).toEqual(blocks);
    expect(projectCanonical(document, {
      profile: "test", collection: "c", thread: "t", message: "m", sourceRevision: "r",
      projectionVersion: canonicalProjectionVersion,
    }).text).toBe(text);
  });

  test("ATX/Setext, block quotes, escaped markers and hard line breaks", () => {
    const doc = parse("# foo #\n\nFoo *bar*\n=========\n\n> # Foo\n> bar\n\n\\*foo*  \nbar", gfm);
    expect(doc.blocks).toMatchObject([
      { kind: "heading", level: 1, legacy: false, children: [{ kind: "text", run: { text: "foo" } }] },
      { kind: "heading", level: 1, children: [{ kind: "text", run: { text: "Foo " } }, { kind: "emphasis" }] },
      { kind: "quote", blocks: [{ kind: "heading", level: 1 }, { kind: "paragraph" }] },
      { kind: "paragraph", children: [{ kind: "text", run: { text: "*foo*" } }, { kind: "break" }, { kind: "text", run: { text: "bar" } }] },
    ]);
  });

  test("fences and code spans do not parse inline emphasis", () => {
    const doc = parse("``` ruby\ndef foo(x)\n  return 3\nend\n```\n\n` foo   bar\nbaz `", gfm);
    expect(doc.blocks).toMatchObject([
      { kind: "code", info: "ruby", copyText: "def foo(x)\n  return 3\nend" },
      { kind: "paragraph", children: [{ kind: "inlineCode", run: { text: "foo   bar baz" } }] },
    ]);
  });

  test("reference identifiers are case-insensitive and first definition wins", () => {
    const doc = parse("[Foo][BaR]\n\n[bar]: https://example.test/first\n[BAR]: https://example.test/second", gfm);
    expect(doc.blocks).toMatchObject([{ kind: "paragraph", children: [{
      kind: "link", target: { kind: "external", url: "https://example.test/first" }, children: [{ run: { text: "Foo" } }],
    }] }]);
    expect(toPlainText(doc, "search")).toBe("Foo");
  });
});

describe("GFM 0.29-gfm subset", () => {
  test("aligns header-width tables, preserves escaped pipes and pads short rows", () => {
    const doc = parse("| abc | defghi |\n:-: | -----------:\nbar \\| baz | `a\\|b`\nbar", gfm);
    expect(doc.blocks).toMatchObject([{ kind: "table", align: ["center", "right"], rows: [
      [{ children: [{ run: { text: "bar | baz" } }] }, { children: [{ kind: "inlineCode", run: { text: "a|b" } }] }],
      [{ children: [{ run: { text: "bar" } }] }, { children: [] }],
    ] }]);
  });

  test("task rows are independent of strike and code syntax", () => {
    const doc = parse("- [ ] foo\n- [x] bar\n- `[x]` ~~baz~~", gfm);
    expect(doc.blocks).toMatchObject([{ kind: "list", ordered: false, items: [
      { checked: false }, { checked: true }, { checked: null, blocks: [{ children: [
        { kind: "inlineCode", run: { text: "[x]" } }, { kind: "text" }, { kind: "strike" },
      ] }] },
    ] }]);
  });

  test("literal and angle autolinks retain their visible labels", () => {
    const doc = parse("www.example.test, https://example.test and hi@example.test or <hi@example.test>.", gfm);
    const paragraph = doc.blocks[0];
    expect(paragraph?.kind).toBe("paragraph");
    if (paragraph?.kind !== "paragraph") return;
    expect(paragraph.children.flatMap((node) => node.kind === "link" ? [node.target] : [])).toEqual([
      { kind: "external", url: "http://www.example.test" },
      { kind: "external", url: "https://example.test" },
      { kind: "external", url: "mailto:hi@example.test" },
      { kind: "external", url: "mailto:hi@example.test" },
    ]);
    expect(toPlainText(doc, "search")).toBe("www.example.test, https://example.test and hi@example.test or hi@example.test.");
  });

  test("Arca-only headings and math do not enter the base profile", () => {
    const source = "**Title**\n\n$$\n- still syntax\n$$";
    expect(parse(source, gfm).blocks.map(({ kind }) => kind)).toEqual(["paragraph", "paragraph", "list"]);
    expect(parse(source, { profile: "arca" }).blocks.map(({ kind }) => kind)).toEqual(["heading", "literal"]);
  });
});
