import type {
  CanonicalMapping, CanonicalProjection, CanonicalRevision, CanonicalSpan,
  MarkdownDocument, MarkdownLinkTarget, MarkdownSourceSpan, MarkdownVariant,
  ParseOptions, PlainTextPurpose, ProjectionKey, RenderedRange, RenderedSelection,
  VariantProjection,
} from "./types.js";

export type * from "./types.js";

function unimplemented(): never {
  throw new Error("Arca Markdown is not implemented yet.");
}

export function parse(source: string, options: ParseOptions): MarkdownDocument {
  void [source, options];
  return unimplemented();
}

export function validateMarkdownLink(destination: string): MarkdownLinkTarget {
  void destination;
  return unimplemented();
}

export function toPlainText(document: MarkdownDocument, purpose: PlainTextPurpose): string {
  void [document, purpose];
  return unimplemented();
}

export function projectVariant(document: MarkdownDocument, variant: MarkdownVariant): VariantProjection {
  void [document, variant];
  return unimplemented();
}

export function projectCanonical(document: MarkdownDocument, key: ProjectionKey): CanonicalProjection {
  void [document, key];
  return unimplemented();
}

export function bindCanonical(projection: CanonicalProjection, expected: CanonicalRevision): CanonicalMapping | null {
  void [projection, expected];
  return unimplemented();
}

export function renderedSelectionToSpan(selection: RenderedSelection, mapping: CanonicalMapping): CanonicalSpan | null {
  void [selection, mapping];
  return unimplemented();
}

export function verifyCanonicalSpan(start: number, end: number, quote: string, mapping: CanonicalMapping): CanonicalSpan | null {
  void [start, end, quote, mapping];
  return unimplemented();
}

export function spanToRenderedRanges(span: CanonicalSpan, mapping: CanonicalMapping): readonly RenderedRange[] | null {
  void [span, mapping];
  return unimplemented();
}

export function renderedSelectionToMarkdownSpan(selection: RenderedSelection, document: MarkdownDocument): MarkdownSourceSpan | null {
  void [selection, document];
  return unimplemented();
}
