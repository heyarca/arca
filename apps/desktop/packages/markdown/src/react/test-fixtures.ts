import type {
  BlockNode, InlineNode, MarkdownDocument, MarkdownSourceSpan, SourceNode, TextRun,
} from "../core/index.js";
import type { RenderLabels } from "./types.js";

export const labels: RenderLabels = {
  copy: "Copy", table: "Table", code: "Code", checkedTask: "Completed item", uncheckedTask: "Incomplete item",
};

export function fixture() {
  let position = 0;
  const source = (): SourceNode => {
    const start = position++;
    const span = { start, end: position };
    return { sourceSpan: span as MarkdownSourceSpan, sourceUtf16: span };
  };
  const run = (text: string, id = `run-${position++}`): TextRun => ({ id, text, sourceSegments: [] });
  const inline = (text: string, kind: "text" | "imageAlt" | "html" | "math" | "inlineCode" | "break" = "text"): InlineNode =>
    ({ ...source(), kind, run: run(text) });
  const paragraph = (...children: InlineNode[]): BlockNode => ({ ...source(), kind: "paragraph", children });
  const document = (...blocks: BlockNode[]): MarkdownDocument => ({ blocks, source: "", profile: "arca" });
  return { source, run, inline, paragraph, document };
}
