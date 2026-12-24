import type { ReactNode, RefObject } from "react";
import type { CanonicalMapping, ExternalMarkdownLink, ProjectionKey } from "../core/index.js";

declare const selectionOwner: unique symbol;

/** A captured selection from one mounted Markdown revision. */
export type MarkdownSelection = { readonly [selectionOwner]: true };

export interface RenderLabels {
  readonly copy: string;
  readonly table: string;
  readonly code: string;
  readonly checkedTask: string;
  readonly uncheckedTask: string;
}

export interface StoredHighlight {
  readonly start: number;
  readonly end: number;
  readonly quote: string;
}

export interface RenderHooks {
  readonly labels: RenderLabels;
  readonly lang?: string;
  readonly onCopyCode?: (payload: string) => void | Promise<void>;
  readonly onOpenLink?: (url: string, kind: ExternalMarkdownLink["kind"]) => void | Promise<void>;
  /** Opens a Markdown file link (and a backticked `.md` path); in a chat, a link to any file by its full path too. Without it those stay plain text. */
  readonly onOpenFile?: (path: string) => void;
  /** Resolves an image destination to a loadable URL; null or absent keeps the alt text. */
  readonly resolveImage?: (src: string) => string | null;
  /** Syntax-highlighted code; null falls back to plain text. */
  readonly highlightCode?: (code: string, language: string | null) => ReactNode | null;
  readonly rootRef?: RefObject<HTMLDivElement | null>;
  /** Supply a bound mapping only for the displayed committed revision. */
  readonly mapping?: CanonicalMapping;
  readonly highlights?: {
    readonly key: ProjectionKey;
    readonly items: readonly StoredHighlight[];
    readonly label: (count: number) => string;
  };
}
