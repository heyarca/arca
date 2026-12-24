import type { List, Nodes, PhrasingContent, TableCell as MdTableCell } from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import { grammar } from "./grammar.js";
import { fullFilePath, markdownFilePath, validateMarkdownLink } from "./links.js";
import type { MarkdownLinkTarget } from "./types.js";

function linkTarget(destination: string): MarkdownLinkTarget {
  const checked = validateMarkdownLink(destination);
  if (checked.kind !== "rejected") return checked;
  const path = markdownFilePath(destination) ?? fullFilePath(destination);
  return path ? { kind: "file", path } : checked;
}
import { provenance } from "./provenance.js";
import { SourceIndex } from "./source.js";
import type { BlockNode, InlineNode, MarkdownDocument, ParseOptions, TableCell, TextRun } from "./types.js";

const maxListDepth = 6;
const gfmCompiler = gfmFromMarkdown().map((extension) =>
  // The lexer emits position-bearing autolinks. Its second, text-only matching
  // pass is not part of the GFM grammar and drops source positions.
  extension.enter?.literalAutolink ? { ...extension, transforms: [] } : extension,
);

export function parse(source: string, { profile }: ParseOptions): MarkdownDocument {
  const index = new SourceIndex(source);
  const original = index.normalized;
  const arca = profile === "arca";
  const { extension, mapped, labels, math, legacyHeadings } = provenance(arca ? original : undefined);
  const tree = fromMarkdown(original, {
    extensions: arca ? [...grammar(original)] : [gfm()],
    mdastExtensions: [gfmCompiler, extension],
  });
  const definitions = new Map<string, string>();
  const pending: Nodes[] = [tree];
  while (pending.length) {
    const node = pending.pop()!;
    if (node.type === "definition" && !definitions.has(node.identifier)) definitions.set(node.identifier, node.url);
    if ("children" in node) {
      for (let i = node.children.length - 1; i >= 0; i--) pending.push(node.children[i]!);
    }
  }
  let id = 0;
  const imageSources: Record<string, string> = {};
  const blocks = tree.children.flatMap((node) => block(node, 0));
  return { source, profile, blocks, ...(Object.keys(imageSources).length ? { imageSources } : {}) };

  function bounds(node: Nodes) {
    const start = node.position?.start.offset;
    const end = node.position?.end.offset;
    if (start === undefined || end === undefined) throw new Error(`Missing source position for ${node.type}.`);
    return { start, end };
  }

  function loc(node: Nodes) {
    const { start, end } = bounds(node);
    return index.node(start, end);
  }

  function literalRun(node: Nodes, text?: string): TextRun {
    const { start, end } = bounds(node);
    const value = text ?? original.slice(start, end);
    return index.run(value, [{ start, end, text: value }], String(id++));
  }

  function run(node: Nodes, text: string): TextRun {
    return index.run(text, mapped.get(node) ?? [], String(id++));
  }

  function block(node: Nodes, depth: number): readonly BlockNode[] {
    const position = loc(node);
    switch (node.type) {
      case "definition": return [];
      case "paragraph": return [{ kind: "paragraph", ...position, children: node.children.map(inline) }];
      case "heading": return [{ kind: "heading", ...position, level: node.depth, legacy: legacyHeadings.has(node), children: node.children.map(inline) }];
      case "blockquote": return [{ kind: "quote", ...position, blocks: node.children.flatMap((child) => block(child, depth)) }];
      case "list": {
        if (arca && depth >= maxListDepth) return [{ kind: "literal", ...position, run: literalRun(node) }];
        if (arca && node.children.length === 1 && node.children[0]?.children.length === 0 &&
            bounds(node).end === original.length && /^(?:[*+-]|\d{1,9}[.)])[ \t]*$/.test(original.slice(bounds(node).start))) {
          return [{ kind: "paragraph", ...position, children: [{ kind: "text", ...position, run: literalRun(node) }] }];
        }
        return [listBlock(node, depth + 1)];
      }
      case "code": {
        const firstLine = original.slice(bounds(node).start, bounds(node).end).split("\n", 1)[0]!;
        const rawInfo = /^(?:`{3,}|~{3,})(.*)$/.exec(firstLine)?.[1];
        const info = arca && rawInfo !== undefined ? rawInfo.trim() : [node.lang, node.meta].filter(Boolean).join(" ");
        return [{ kind: "code", ...position, info: info || null, run: run(node, node.value), copyText: node.value }];
      }
      case "thematicBreak": return [{ kind: "thematicBreak", ...position }];
      case "html": return [{ kind: "literal", ...position, run: run(node, node.value) }];
      case "table": {
        const align = node.align ?? [];
        const [header, ...rows] = node.children;
        return [{
          kind: "table", ...position, align,
          header: header?.children.map(cell) ?? [],
          rows: rows.map((row) => Array.from({ length: align.length }, (_, i) => {
            const present = row.children[i];
            if (present) return cell(present);
            const { end } = bounds(row);
            return { ...index.node(end, end), children: [] };
          })),
        }];
      }
      default: return [{ kind: "literal", ...position, run: literalRun(node) }];
    }
  }

  function listBlock(node: List, depth: number): BlockNode {
    return {
      kind: "list", ...loc(node), ordered: node.ordered === true, start: node.start ?? null,
      items: node.children.map((item) => ({
        ...loc(item), checked: item.checked ?? null, blocks: item.children.flatMap((child) => block(child, depth)),
      })),
    };
  }

  function cell(node: MdTableCell): TableCell {
    return { ...loc(node), children: node.children.map(inline) };
  }

  function inline(node: PhrasingContent): InlineNode {
    const position = loc(node);
    switch (node.type) {
      case "text": return { kind: "text", ...position, run: run(node, node.value) };
      case "html": return { kind: math.has(node) ? "math" : "html", ...position, run: run(node, node.value) };
      case "inlineCode": return { kind: "inlineCode", ...position, run: run(node, node.value.replace(/\n/g, " ")) };
      case "break": return { kind: "break", ...position, run: literalRun(node, "\n") };
      case "emphasis": case "strong": return { kind: node.type, ...position, children: node.children.map(inline) };
      case "delete": return { kind: "strike", ...position, children: node.children.map(inline) };
      case "image": case "imageReference": {
        const children = labels.get(node);
        const src = node.type === "image" ? node.url : definitions.get(node.identifier);
        const alt = children ? altRun(children) : run(node, node.alt ?? "");
        if (src) imageSources[alt.id] = src;
        return { kind: "imageAlt", ...position, run: alt };
      }
      case "link": case "linkReference":
        return {
          kind: "link", ...position,
          target: linkTarget(node.type === "link" ? node.url : (definitions.get(node.identifier) ?? "")),
          children: node.children.map(inline),
        };
      default: return { kind: "text", ...position, run: literalRun(node) };
    }
  }

  function altRun(children: readonly PhrasingContent[]): TextRun {
    const sourceSegments: TextRun["sourceSegments"][number][] = [];
    let text = "";
    for (const node of children.map(inline)) append(node);
    return { id: String(id++), text, sourceSegments };

    function append(node: InlineNode) {
      if ("children" in node) {
        node.children.forEach(append);
        return;
      }
      const offset = text.length;
      for (const { textUtf16, sourceSpan } of node.run.sourceSegments) {
        sourceSegments.push({ textUtf16: { start: offset + textUtf16.start, end: offset + textUtf16.end }, sourceSpan });
      }
      text += node.run.text;
    }
  }
}
