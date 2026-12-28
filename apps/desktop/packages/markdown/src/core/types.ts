declare const markdownBytes: unique symbol;
declare const canonicalBytes: unique symbol;

/** Offsets in the original authored Markdown, including its original line endings. */
export type MarkdownSourceSpan = Readonly<{
  start: number;
  end: number;
  [markdownBytes]: true;
}>;

/** Offsets in the verified revision's canonical plain text. */
export type CanonicalSpan = Readonly<{
  start: number;
  end: number;
  [canonicalBytes]: true;
}>;

export interface Utf16Span {
  readonly start: number;
  readonly end: number;
}

export type MarkdownProfile = "arca" | "gfm";
export interface ParseOptions {
  readonly profile: MarkdownProfile;
}

export interface MarkdownDocument {
  readonly source: string;
  readonly profile: MarkdownProfile;
  readonly blocks: readonly BlockNode[];
  /** Image destinations as written, by the alt run id; outside the block contract. */
  readonly imageSources?: Readonly<Record<string, string>>;
}

export interface SourceNode {
  readonly sourceSpan: MarkdownSourceSpan;
  readonly sourceUtf16: Utf16Span;
}

export interface TextSourceSegment {
  readonly textUtf16: Utf16Span;
  readonly sourceSpan: MarkdownSourceSpan;
}

export interface TextRun {
  readonly id: string;
  readonly text: string;
  readonly sourceSegments: readonly TextSourceSegment[];
}

export type InlineNode = SourceNode & (
  | { readonly kind: "text" | "html" | "math" | "inlineCode" | "break"; readonly run: TextRun }
  | { readonly kind: "imageAlt"; readonly run: TextRun }
  | { readonly kind: "emphasis" | "strong" | "strike"; readonly children: readonly InlineNode[] }
  | { readonly kind: "link"; readonly target: MarkdownLinkTarget; readonly children: readonly InlineNode[] }
);

export interface ExternalMarkdownLink {
  readonly kind: "external";
  readonly url: string;
}

/** A path to a Markdown file, or the full path of any file. Opens only through a host that checks it (RenderHooks.onOpenFile). */
export interface FileMarkdownLink {
  readonly kind: "file";
  readonly path: string;
}

export type MarkdownLinkTarget = ExternalMarkdownLink | FileMarkdownLink | { readonly kind: "rejected" };

/** Constructed only by the host from access-checked app data, not from Markdown. */
export type AppLinkTarget =
  | { readonly kind: "memory"; readonly memoryId: string }
  | { readonly kind: "document"; readonly documentId: string };

export interface ListItem extends SourceNode {
  readonly checked: boolean | null;
  readonly blocks: readonly BlockNode[];
}

export interface TableCell extends SourceNode {
  readonly children: readonly InlineNode[];
}

export type TableAlignment = "left" | "center" | "right" | null;

export type BlockNode = SourceNode & (
  | { readonly kind: "paragraph"; readonly children: readonly InlineNode[] }
  | { readonly kind: "heading"; readonly level: 1 | 2 | 3 | 4 | 5 | 6; readonly legacy: boolean; readonly children: readonly InlineNode[] }
  | { readonly kind: "quote"; readonly blocks: readonly BlockNode[] }
  | { readonly kind: "list"; readonly ordered: boolean; readonly start: number | null; readonly items: readonly ListItem[] }
  | { readonly kind: "table"; readonly align: readonly TableAlignment[]; readonly header: readonly TableCell[]; readonly rows: readonly (readonly TableCell[])[] }
  | { readonly kind: "code"; readonly info: string | null; readonly run: TextRun; readonly copyText: string }
  | { readonly kind: "literal"; readonly run: TextRun }
  | { readonly kind: "thematicBreak" }
);

export type MarkdownVariant = "chat" | "wiki" | "compact";
export type VariantProjection =
  | { readonly kind: "chat" | "wiki"; readonly blocks: readonly BlockNode[]; readonly showCodeHeader: boolean }
  | { readonly kind: "compact"; readonly text: string };
export type PlainTextPurpose = "compact" | "search";

export interface ProjectionKey {
  /** Authenticated account/profile ID, distinct from the Markdown grammar profile. */
  readonly profile: string;
  readonly collection: string;
  readonly thread: string;
  readonly message: string;
  readonly sourceRevision: string;
  readonly projectionVersion: string;
}

export interface CanonicalRevision {
  readonly key: ProjectionKey;
  readonly text: string;
}

export interface CanonicalRun {
  readonly run: TextRun;
  readonly canonicalUtf16: Utf16Span;
}

export interface CanonicalProjection extends CanonicalRevision {
  readonly runs: readonly CanonicalRun[];
}

declare const boundMapping: unique symbol;
export interface CanonicalMapping {
  readonly projection: CanonicalProjection;
  readonly [boundMapping]: true;
}

export interface RenderedPoint {
  readonly runId: string;
  readonly offset: number;
}

export interface RenderedSelection {
  readonly start: RenderedPoint;
  readonly end: RenderedPoint;
}

export interface RenderedRange {
  readonly runId: string;
  readonly textUtf16: Utf16Span;
}
