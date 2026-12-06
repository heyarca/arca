import type { KeyboardEvent } from "react";
import type { DiagramSpec } from "../data/localMeetings";
import "../styles/meeting-diagram.css";

// A deterministic layered layout: no layout library, same spec → same picture.
const W = 168, H = 50, GX = 18, GY = 38, PAD = 14, COLS = 4;
const TIME_LABEL = 92, TIME_W = 260;
/** Line budget in "latin character" units; Hangul and other wide letters count about double. */
const LINE_UNITS = 21;

export interface PlacedNode { id: string; label: string; group?: string; ref?: string; x: number; y: number; lines: string[] }
export interface PlacedEdge { from: string; to: string; label?: string; path: string; lx: number; ly: number }
export interface DiagramLayout { width: number; height: number; nodes: PlacedNode[]; edges: PlacedEdge[] }

const units = (char: string) => /[\u1100-\u11ff\u3000-\u9fff\uac00-\ud7af\uff00-\uffef]/u.test(char) ? 1.8 : 1;

/** At most two lines; the second ends with an ellipsis when the label does not fit. */
export function wrap(label: string): string[] {
  const lines: string[] = [];
  let line = "", used = 0;
  for (const word of label.split(/\s+/).filter(Boolean)) {
    const size = [...word].reduce((sum, c) => sum + units(c), 0);
    if (line && used + 1 + size <= LINE_UNITS) { line += " " + word; used += 1 + size; continue; }
    if (line) lines.push(line);
    line = word; used = size;
  }
  if (line) lines.push(line);
  const fit = (text: string, budget: number) => {
    let out = "", total = 0;
    for (const c of text) { if (total + units(c) > budget) return out.trimEnd() + "…"; out += c; total += units(c); }
    return out;
  };
  if (lines.length <= 2) return lines.map((l) => fit(l, LINE_UNITS));
  return [fit(lines[0]!, LINE_UNITS), fit(lines.slice(1).join(" "), LINE_UNITS - 1).replace(/…?$/, "…")];
}

/** Longest-path ranks over the edges; nodes in a cycle fall to the row after what is placed. */
function ranks(spec: DiagramSpec) {
  const rank = new Map<string, number>();
  const incoming = new Map(spec.nodes.map((n) => [n.id, 0]));
  for (const e of spec.edges) incoming.set(e.to, (incoming.get(e.to) ?? 0) + 1);
  const queue = spec.nodes.filter((n) => incoming.get(n.id) === 0).map((n) => n.id);
  for (const id of queue) rank.set(id, 0);
  while (queue.length) {
    const id = queue.shift()!;
    for (const e of spec.edges.filter((edge) => edge.from === id)) {
      rank.set(e.to, Math.max(rank.get(e.to) ?? 0, rank.get(id)! + 1));
      incoming.set(e.to, incoming.get(e.to)! - 1);
      if (incoming.get(e.to) === 0) queue.push(e.to);
    }
  }
  let next = Math.max(-1, ...rank.values()) + 1;
  for (const n of spec.nodes) if (!rank.has(n.id)) rank.set(n.id, next++);
  return rank;
}

export function layoutDiagram(spec: DiagramSpec): DiagramLayout {
  if (spec.kind === "timeline") {
    const nodes = spec.nodes.map((n, i) => ({ ...n, x: PAD + TIME_LABEL, y: PAD + i * (H + 14), lines: wrap(n.label) }));
    const links = spec.edges.length ? spec.edges : nodes.slice(1).map((n, i) => ({ from: nodes[i]!.id, to: n.id }));
    const at = new Map(nodes.map((n) => [n.id, n]));
    const edges = links.flatMap((e) => {
      const a = at.get(e.from), b = at.get(e.to);
      if (!a || !b) return [];
      const x = PAD + TIME_LABEL - 12;
      return [{ ...e, path: `M${x} ${a.y + H / 2}L${x} ${b.y + H / 2}`, lx: x, ly: (a.y + b.y + H) / 2 }];
    });
    return { width: PAD * 2 + TIME_LABEL + TIME_W, height: PAD * 2 + nodes.length * (H + 14) - 14, nodes, edges };
  }
  const rank = ranks(spec);
  const rows: (typeof spec.nodes)[] = [];
  const byRank = new Map<number, typeof spec.nodes>();
  for (const n of spec.nodes) byRank.set(rank.get(n.id)!, [...(byRank.get(rank.get(n.id)!) ?? []), n]);
  for (const key of [...byRank.keys()].sort((a, b) => a - b)) {
    const list = byRank.get(key)!;
    for (let i = 0; i < list.length; i += COLS) rows.push(list.slice(i, i + COLS));
  }
  const widest = Math.max(...rows.map((r) => r.length));
  const width = PAD * 2 + widest * W + (widest - 1) * GX;
  const nodes: PlacedNode[] = rows.flatMap((row, r) => {
    const rowWidth = row.length * W + (row.length - 1) * GX;
    const left = (width - rowWidth) / 2;
    return row.map((n, c) => ({ ...n, x: left + c * (W + GX), y: PAD + r * (H + GY), lines: wrap(n.label) }));
  });
  const at = new Map(nodes.map((n) => [n.id, n]));
  const edges: PlacedEdge[] = spec.edges.flatMap((e) => {
    const a = at.get(e.from), b = at.get(e.to);
    if (!a || !b) return [];
    if (b.y > a.y) {
      const [x1, y1, x2, y2] = [a.x + W / 2, a.y + H, b.x + W / 2, b.y];
      const bend = (y2 - y1) / 2;
      return [{ ...e, path: `M${x1} ${y1}C${x1} ${y1 + bend} ${x2} ${y2 - bend} ${x2} ${y2}`, lx: (x1 + x2) / 2, ly: (y1 + y2) / 2 }];
    }
    // Same row or upward: arc over the gap between the two boxes.
    const leftToRight = a.x <= b.x;
    const [x1, x2] = leftToRight ? [a.x + W, b.x] : [a.x, b.x + W];
    const [y1, y2] = [a.y + H / 2, b.y + H / 2];
    const lift = Math.max(24, Math.abs(y2 - y1) / 2);
    return [{ ...e, path: `M${x1} ${y1}C${x1 + (leftToRight ? lift : -lift)} ${y1} ${x2 + (leftToRight ? -lift : lift)} ${y2} ${x2} ${y2}`, lx: (x1 + x2) / 2, ly: (y1 + y2) / 2 - 6 }];
  });
  return { width, height: PAD * 2 + rows.length * (H + GY) - GY, nodes, edges };
}

/** The drawn diagram. Nodes that point at part of the note are buttons (`onSelect` scrolls there). */
export function MeetingDiagram({ spec, onSelect }: { spec: DiagramSpec; onSelect?: (ref: string) => void }) {
  const layout = layoutDiagram(spec);
  const timeline = spec.kind === "timeline";
  const width = timeline ? TIME_W : W;
  const activate = (ref?: string) => { if (ref && onSelect) onSelect(ref); };
  const key = (ref: string | undefined) => (event: KeyboardEvent) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    activate(ref);
  };
  return (
    <svg className="meeting-diagram" data-kind={spec.kind} role="group" aria-label={spec.title}
      viewBox={`0 0 ${layout.width} ${layout.height}`} width={layout.width} preserveAspectRatio="xMidYMin meet">
      <defs>
        <marker id="meeting-diagram-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
          <path d="M0 0L8 4L0 8z" className="meeting-diagram-arrowhead" />
        </marker>
      </defs>
      {layout.edges.map((e, i) => (
        <g key={`${e.from}-${e.to}-${i}`} className="meeting-diagram-edge">
          <path d={e.path} markerEnd={timeline ? undefined : "url(#meeting-diagram-arrow)"} />
          {e.label && !timeline && <text x={e.lx} y={e.ly} textAnchor="middle" dominantBaseline="middle">{e.label}</text>}
        </g>
      ))}
      {layout.nodes.map((n) => {
        const linked = Boolean(n.ref && onSelect);
        const top = n.y + H / 2 - (n.lines.length - 1) * 8;
        return (
          <g key={n.id} className="meeting-diagram-node" data-ref={n.ref} data-accent={n.ref?.startsWith("decision") || undefined}
            {...(linked ? { role: "button", tabIndex: 0, "aria-label": n.label, onClick: () => activate(n.ref), onKeyDown: key(n.ref) } : {})}>
            {timeline && <>
              <circle cx={n.x - 12} cy={n.y + H / 2} r={4.5} className="meeting-diagram-dot" />
              {n.group && <text x={n.x - 24} y={n.y + H / 2} textAnchor="end" dominantBaseline="middle" className="meeting-diagram-group">{n.group}</text>}
            </>}
            <rect x={n.x} y={n.y} width={width} height={H} rx={12} />
            <text x={n.x + (timeline ? 14 : width / 2)} y={top} textAnchor={timeline ? "start" : "middle"} dominantBaseline="middle">
              {n.lines.map((line, i) => <tspan key={i} x={n.x + (timeline ? 14 : width / 2)} dy={i ? 16 : 0}>{line}</tspan>)}
            </text>
          </g>
        );
      })}
    </svg>
  );
}
