import type {
  BlockNode, CanonicalProjection, CanonicalRun, InlineNode, MarkdownDocument,
  MarkdownVariant, PlainTextPurpose, ProjectionKey, TextRun, VariantProjection,
} from "./types.js";

// Local test contract. Bind only when Harness supplies the same named version and exact text.
export const canonicalProjectionVersion = "arca-visible-text-v1";

type Piece = string | TextRun;

function* inlineText(nodes: readonly InlineNode[]): IterableIterator<TextRun> {
  for (const node of nodes) {
    if ("run" in node) yield node.run;
    else yield* inlineText(node.children);
  }
}

function* separated<T>(items: readonly T[], separator: string, emit: (item: T, index: number) => Iterable<Piece>): IterableIterator<Piece> {
  let index = 0;
  for (const item of items) {
    if (index) yield separator;
    yield* emit(item, index++);
  }
}

function* blockText(blocks: readonly BlockNode[], compact: boolean): IterableIterator<Piece> {
  const blockSeparator = compact ? " " : "\n";
  const visible = compact ? blocks : blocks.filter((block) => block.kind !== "thematicBreak");
  yield* separated(visible, blockSeparator, function* (block) {
    switch (block.kind) {
      case "heading": case "paragraph":
        if (compact) yield Array.from(inlineText(block.children), (run) => run.text).join("").replace(/[ \t]*\n[ \t]*/g, " ");
        else yield* inlineText(block.children);
        break;
      case "code": case "literal":
        yield block.run;
        break;
      case "thematicBreak":
        if (compact) yield "—";
        break;
      case "quote":
        yield* blockText(block.blocks, compact);
        break;
      case "list":
        yield* separated(block.items, blockSeparator, function* (item, index) {
          if (compact) {
            if (block.ordered) yield `${(block.start ?? 1) + index}. `;
            if (item.checked !== null) yield item.checked ? "☑ " : "☐ ";
            else if (!block.ordered) yield "• ";
          }
          yield* blockText(item.blocks, compact);
        });
        break;
      case "table": {
        const rows = [block.header, ...block.rows];
        if (compact) {
          const cells = rows.flat().map((cell) => Array.from(inlineText(cell.children), (run) => run.text).join(""));
          yield cells.filter(Boolean).join(" ");
        } else {
          yield* separated(rows, "\n", (row) => separated(row, "\t", (cell) => inlineText(cell.children)));
        }
        break;
      }
    }
  });
}

export function toPlainText(document: MarkdownDocument, purpose: PlainTextPurpose): string {
  const pieces = Array.from(blockText(document.blocks, purpose === "compact"), (piece) => typeof piece === "string" ? piece : piece.text);
  const value = pieces.join("");
  return purpose === "compact" ? value : value.replace(/\s+/gu, " ").trim();
}

export function projectVariant(document: MarkdownDocument, variant: MarkdownVariant): VariantProjection {
  if (variant === "compact") return { kind: variant, text: toPlainText(document, "compact") };
  return { kind: variant, blocks: document.blocks, showCodeHeader: variant === "chat" };
}

const generatedProjections = new WeakSet<CanonicalProjection>();

export function isGeneratedProjection(projection: CanonicalProjection): boolean {
  return generatedProjections.has(projection);
}

export function projectCanonical(document: MarkdownDocument, key: ProjectionKey): CanonicalProjection {
  const { text, runs } = renderedText(document);
  for (const entry of runs) {
    for (const segment of entry.run.sourceSegments) {
      Object.freeze(segment.sourceSpan);
      Object.freeze(segment.textUtf16);
      Object.freeze(segment);
    }
    Object.freeze(entry.run.sourceSegments);
    Object.freeze(entry.run);
    Object.freeze(entry.canonicalUtf16);
    Object.freeze(entry);
  }
  const projection = Object.freeze({ key: Object.freeze({ ...key }), text, runs: Object.freeze(runs) });
  generatedProjections.add(projection);
  return projection;
}

export function renderedText(document: MarkdownDocument): Pick<CanonicalProjection, "text" | "runs"> {
  let offset = 0;
  const runs: CanonicalRun[] = [];
  const pieces: string[] = [];
  for (const piece of blockText(document.blocks, false)) {
    const text = typeof piece === "string" ? piece : piece.text;
    if (typeof piece !== "string" && text) runs.push({ run: piece, canonicalUtf16: { start: offset, end: offset + text.length } });
    pieces.push(text);
    offset += text.length;
  }
  return { text: pieces.join(""), runs };
}
