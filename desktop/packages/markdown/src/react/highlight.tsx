import { useCallback } from "react";
import { spanToRenderedRanges, verifyCanonicalSpan } from "../core/index.js";
import type { CanonicalMapping, TextRun, Utf16Span } from "../core/index.js";
import { mountedRuns } from "./selection.js";
import type { RenderHooks } from "./types.js";

interface RunMarks {
  readonly run: TextRun;
  readonly ranges: Utf16Span[];
}

export function projectMarks(mapping: CanonicalMapping, highlights: NonNullable<RenderHooks["highlights"]>) {
  const marks = new Map<string, RunMarks>();
  const key = mapping.projection.key;
  const scope = highlights.key;
  if (key.profile !== scope.profile || key.collection !== scope.collection || key.thread !== scope.thread ||
      key.message !== scope.message || key.sourceRevision !== scope.sourceRevision ||
      key.projectionVersion !== scope.projectionVersion) return marks;

  const runs = new Map(mapping.projection.runs.map(({ run }) => [run.id, run]));
  for (const { start, end, quote } of highlights.items) {
    const span = verifyCanonicalSpan(start, end, quote, mapping);
    if (!span) continue;
    for (const { runId, textUtf16 } of spanToRenderedRanges(span, mapping) ?? []) {
      const run = runs.get(runId);
      if (!run) continue;
      const entry = marks.get(runId);
      if (entry) entry.ranges.push(textUtf16);
      else marks.set(runId, { run, ranges: [textUtf16] });
    }
  }
  return marks;
}

export function SelectableRun({ run, marks, label }: {
  readonly run: TextRun;
  readonly marks: RunMarks | undefined;
  readonly label: NonNullable<RenderHooks["highlights"]>["label"] | undefined;
}) {
  const ref = useCallback((element: HTMLSpanElement | null) => {
    if (!element) return;
    mountedRuns.set(element, run);
    return () => { mountedRuns.delete(element); };
  }, [run]);

  if (!label || marks?.run !== run) return <span ref={ref} data-markdown-run={run.id}>{run.text}</span>;

  const edges = new Map([[0, 0], [run.text.length, 0]]);
  for (const { start, end } of marks.ranges) {
    edges.set(start, (edges.get(start) ?? 0) + 1);
    edges.set(end, (edges.get(end) ?? 0) - 1);
  }
  const offsets = [...edges.keys()].sort((a, b) => a - b);
  let count = 0;
  let start = 0;
  const children = offsets.slice(1).map((end) => {
    count += edges.get(start) ?? 0;
    const text = run.text.slice(start, end);
    const key = start;
    start = end;
    return count > 0 ? <mark key={key} role="group" aria-label={label(count)}>{text}</mark> : text;
  });
  return <span ref={ref} data-markdown-run={run.id}>{children}</span>;
}
