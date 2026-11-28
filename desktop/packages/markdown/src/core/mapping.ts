import { canonicalProjectionVersion, isGeneratedProjection, renderedText } from "./projection.js";
import { utf8Boundaries } from "./source.js";
import type {
  CanonicalMapping, CanonicalProjection, CanonicalRevision, CanonicalRun, CanonicalSpan,
  MarkdownDocument, MarkdownSourceSpan, ProjectionKey, RenderedPoint, RenderedRange,
  RenderedSelection, TextRun,
} from "./types.js";

const keys: readonly (keyof ProjectionKey)[] = [
  "profile", "collection", "thread", "message", "sourceRevision", "projectionVersion",
];
const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

interface Binding {
  readonly runs: ReadonlyMap<string, CanonicalRun>;
  readonly bytes: Int32Array;
  readonly graphemes: readonly number[];
  readonly graphemeUtf16: ReadonlyMap<number, number>;
}

const bindings = new WeakMap<CanonicalMapping, Binding>();
const spanOwners = new WeakMap<CanonicalSpan, CanonicalProjection>();

type RenderedText = Pick<CanonicalProjection, "text" | "runs">;

export function bindCanonical(projection: CanonicalProjection, expected: CanonicalRevision): CanonicalMapping | null {
  if (!isGeneratedProjection(projection) || projection.key.projectionVersion !== canonicalProjectionVersion ||
      projection.text !== expected.text || !keys.every((key) => projection.key[key] && projection.key[key] === expected.key[key])) return null;
  const binding = indexRenderedText(projection);
  if (!binding) return null;
  const mapping = Object.freeze({ projection }) as CanonicalMapping;
  bindings.set(mapping, binding);
  return mapping;
}

function indexRenderedText(projection: RenderedText): Binding | null {
  const runs = new Map<string, CanonicalRun>();
  const bytes = utf8Boundaries(projection.text);
  for (const entry of projection.runs) {
    const { run, canonicalUtf16: { start, end } } = entry;
    if (bytes[start] === -1 || bytes[end] === -1 || runs.has(run.id)) return null;
    runs.set(run.id, entry);
  }
  const graphemes = Array.from(segmenter.segment(projection.text), ({ index }) => index);
  graphemes.push(projection.text.length);
  const graphemeUtf16 = new Map(graphemes.map((index) => [bytes[index]!, index]));
  return { runs, bytes, graphemes, graphemeUtf16 };
}

function locate(binding: Binding, point: RenderedPoint): number | undefined {
  const entry = binding.runs.get(point.runId);
  if (!entry || !Number.isInteger(point.offset) || point.offset < 0 || point.offset > entry.run.text.length) return;
  const index = entry.canonicalUtf16.start + point.offset;
  if ((binding.bytes[index] ?? -1) >= 0) return index;
}

function graphemeBoundary(graphemes: readonly number[], index: number, ceil: boolean): number {
  let lo = 0;
  let hi = graphemes.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (graphemes[mid]! < index) lo = mid + 1;
    else hi = mid;
  }
  return graphemes[ceil || graphemes[lo] === index ? lo : lo - 1]!;
}

function coveredRuns(projection: RenderedText, start: number, end: number): readonly RenderedRange[] | null {
  const ranges: RenderedRange[] = [];
  let beginsInRun = false;
  let endsInRun = false;
  for (const { run, canonicalUtf16: pos } of projection.runs) {
    if (pos.end <= start) continue;
    if (pos.start >= end) break;
    beginsInRun ||= pos.start <= start;
    endsInRun ||= pos.end >= end;
    ranges.push({ runId: run.id, textUtf16: { start: Math.max(0, start - pos.start), end: Math.min(pos.end, end) - pos.start } });
  }
  return beginsInRun && endsInRun ? ranges : null;
}

function makeSpan(start: number, end: number, projection: CanonicalProjection): CanonicalSpan {
  const span = Object.freeze({ start, end }) as CanonicalSpan;
  spanOwners.set(span, projection);
  return span;
}

export function renderedSelectionToSpan(selection: RenderedSelection, mapping: CanonicalMapping): CanonicalSpan | null {
  const binding = bindings.get(mapping);
  if (!binding) return null;
  const bounds = selectionBounds(selection, binding);
  if (!bounds || !coveredRuns(mapping.projection, bounds.start, bounds.end)) return null;
  return makeSpan(binding.bytes[bounds.start]!, binding.bytes[bounds.end]!, mapping.projection);
}

function selectionBounds(selection: RenderedSelection, binding: Binding) {
  const a = locate(binding, selection.start);
  const b = locate(binding, selection.end);
  if (a === undefined || b === undefined || a === b) return null;
  return {
    start: graphemeBoundary(binding.graphemes, Math.min(a, b), false),
    end: graphemeBoundary(binding.graphemes, Math.max(a, b), true),
  };
}

export function verifyCanonicalSpan(start: number, end: number, quote: string, mapping: CanonicalMapping): CanonicalSpan | null {
  const binding = bindings.get(mapping);
  if (!binding || start >= end) return null;
  const a = binding.graphemeUtf16.get(start);
  const b = binding.graphemeUtf16.get(end);
  if (a === undefined || b === undefined || mapping.projection.text.slice(a, b) !== quote ||
      !coveredRuns(mapping.projection, a, b)) return null;
  return makeSpan(start, end, mapping.projection);
}

export function spanToRenderedRanges(span: CanonicalSpan, mapping: CanonicalMapping): readonly RenderedRange[] | null {
  const binding = bindings.get(mapping);
  if (!binding || spanOwners.get(span) !== mapping.projection) return null;
  const a = binding.graphemeUtf16.get(span.start);
  const b = binding.graphemeUtf16.get(span.end);
  return a === undefined || b === undefined ? null : coveredRuns(mapping.projection, a, b);
}

export function renderedSelectionToMarkdownSpan(selection: RenderedSelection, document: MarkdownDocument): MarkdownSourceSpan | null {
  const projection = renderedText(document);
  const binding = indexRenderedText(projection);
  if (!binding) return null;
  const bounds = selectionBounds(selection, binding);
  const ranges = bounds && coveredRuns(projection, bounds.start, bounds.end);
  if (!ranges) return null;
  let start: number | undefined;
  let end: number | undefined;
  for (const { runId, textUtf16 } of ranges) {
    const run = binding.runs.get(runId)!.run;
    const range = sourceRange(run, textUtf16.start, textUtf16.end);
    if (range === null || (range && end !== undefined && range.start < end)) return null;
    if (range) {
      start ??= range.start;
      end = range.end;
    }
  }
  return start === undefined || end === undefined ? null : { start, end } as MarkdownSourceSpan;
}

function sourceRange(run: TextRun, start: number, end: number): MarkdownSourceSpan | null | undefined {
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end > run.text.length || start > end) return null;
  if (start === end) return undefined;
  const a = run.sourceSegments.findIndex(({ textUtf16 }) => textUtf16.start === start);
  if (a === -1) return null;
  const initial = run.sourceSegments[a]!;
  let at = start;
  let previous = initial.sourceSpan.start;
  for (let i = a; i < run.sourceSegments.length && at < end; i++) {
    const segment = run.sourceSegments[i]!;
    if (segment.textUtf16.start !== at || segment.sourceSpan.start < previous) return null;
    at = segment.textUtf16.end;
    previous = segment.sourceSpan.end;
  }
  return at === end ? { start: initial.sourceSpan.start, end: previous } as MarkdownSourceSpan : null;
}
