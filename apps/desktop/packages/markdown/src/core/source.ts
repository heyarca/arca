import type { MarkdownSourceSpan, SourceNode, TextRun, TextSourceSegment } from "./types.js";

/** Maps scalar boundaries in a JS string to the bytes of its UTF-8 encoding. */
export function utf8Boundaries(text: string): Int32Array {
  const offsets = new Int32Array(text.length + 1).fill(-1);
  let index = 0;
  let bytes = 0;
  for (const scalar of text) {
    offsets[index] = bytes;
    const code = scalar.codePointAt(0)!;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
    index += scalar.length;
  }
  offsets[index] = bytes;
  return offsets;
}

export interface Atom {
  readonly start: number;
  readonly end: number;
  readonly text: string;
}

export class SourceIndex {
  readonly normalized: string;
  private readonly originalUtf16: Uint32Array;
  private readonly originalBytes: Int32Array;

  constructor(source: string) {
    this.normalized = source.replace(/\r\n?/g, "\n");
    this.originalBytes = utf8Boundaries(source);
    this.originalUtf16 = new Uint32Array(this.normalized.length + 1);
    for (let normalized = 0, original = 0; normalized <= this.normalized.length; normalized++, original++) {
      this.originalUtf16[normalized] = original;
      if (source[original] === "\r" && source[original + 1] === "\n") original++;
    }
  }

  node(start: number, end: number): SourceNode {
    const originalStart = this.originalUtf16[start]!;
    const originalEnd = this.originalUtf16[end]!;
    return {
      sourceUtf16: { start: originalStart, end: originalEnd },
      sourceSpan: this.span(start, end),
    };
  }

  span(start: number, end: number): MarkdownSourceSpan {
    return {
      start: this.originalBytes[this.originalUtf16[start]!]!,
      end: this.originalBytes[this.originalUtf16[end]!]!,
    } as MarkdownSourceSpan;
  }

  run(text: string, atoms: readonly Atom[], id: string): TextRun {
    const sourceSegments: TextSourceSegment[] = [];
    let offset = 0;
    for (const atom of atoms) {
      if (!atom.text) continue;
      if (atom.text === this.normalized.slice(atom.start, atom.end)) {
        let source = atom.start;
        for (const scalar of atom.text) {
          const end = offset + scalar.length;
          sourceSegments.push({ textUtf16: { start: offset, end }, sourceSpan: this.span(source, source + scalar.length) });
          source += scalar.length;
          offset = end;
        }
      } else {
        const end = offset + atom.text.length;
        sourceSegments.push({ textUtf16: { start: offset, end }, sourceSpan: this.span(atom.start, atom.end) });
        offset = end;
      }
    }
    return { id, text, sourceSegments: atoms.map((atom) => atom.text).join("") === text ? sourceSegments : [] };
  }
}
