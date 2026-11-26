import { canonicalProjectionVersion, visibleRuns } from "./projection.js";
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

export function bindCanonical(projection: CanonicalProjection, expected: CanonicalRevision): CanonicalMapping | null {
  if (projection.key.projectionVersion !== canonicalProjectionVersion || projection.text !== expected.text ||
      !keys.every((key) => projection.key[key] && projection.key[key] === expected.key[key])) return null;
  const runs = new Map<string, CanonicalRun>();
  const bytes = utf8Boundaries(projection.text);
  let previous = 0;
  for (const entry of projection.runs) {
    const { run, canonicalUtf16: { start, end } } = entry;
    if (!Number.isInteger(start) || !Number.isInteger(end) || start < previous || end <= start ||
        end > projection.text.length || bytes[start] === -1 || bytes[end] === -1 ||
        projection.text.slice(start, end) !== run.text || runs.has(run.id)) return null;
    runs.set(run.id, entry);
    previous = end;
  }
  const graphemes = Array.from(segmenter.segment(projection.text), ({ index }) => index);
  graphemes.push(projection.text.length);
  const graphemeUtf16 = new Map(graphemes.map((index) => [bytes[index]!, index]));
  const mapping = { projection } as CanonicalMapping;
  bindings.set(mapping, { runs, bytes, graphemes, graphemeUtf16 });
  return mapping;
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

function coveredRuns(projection: CanonicalProjection, start: number, end: number): readonly RenderedRange[] | null {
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
  const a = locate(binding, selection.start);
  const b = locate(binding, selection.end);
  if (a === undefined || b === undefined || a === b) return null;
  const start = graphemeBoundary(binding.graphemes, Math.min(a, b), false);
  const end = graphemeBoundary(binding.graphemes, Math.max(a, b), true);
  if (!coveredRuns(mapping.projection, start, end)) return null;
  return makeSpan(binding.bytes[start]!, binding.bytes[end]!, mapping.projection);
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
  const runs = visibleRuns(document);
  const a = runs.findIndex(({ id }) => id === selection.start.runId);
  const b = runs.findIndex(({ id }) => id === selection.end.runId);
  if (a < 0 || b < 0) return null;
  const reverse = a > b || (a === b && selection.start.offset > selection.end.offset);
  const [first, last] = reverse ? [b, a] : [a, b];
  const firstOffset = reverse ? selection.end.offset : selection.start.offset;
  const lastOffset = reverse ? selection.start.offset : selection.end.offset;
  if (first === last && firstOffset === lastOffset) return null;
  let start: number | undefined;
  let end: number | undefined;
  for (let i = first; i <= last; i++) {
    const run = runs[i]!;
    const a = i === first ? firstOffset : 0;
    const b = i === last ? lastOffset : run.text.length;
    const range = sourceRange(run, a, b);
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
