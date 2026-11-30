import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import sidebarMemoryGlyph from "../../assets/swift/MacSidebarMemory.svg?no-inline";
import { useLanguage } from "../../strings/language";
import type { Translate } from "../../strings/catalog";
import type { Language } from "../../strings/catalog";
import { GlassPillButton, RoundButton, TitlePill } from "./Chrome";
import { isSameDay, localized, monthDay } from "./format";
import { NODE_KINDS, MemoryLayout, buildBaselineEdges, nodeMatches } from "./sim";
import type { SimEdge } from "./sim";
import { LocalSymbol } from "./symbols";
import "../../styles/swift-local.css";

export type MemoryNodeKind = "user" | "preference" | "project" | "fact" | "insight" | "session";

/** One memory of the local brain, mirroring the BrainEngine.Node fields the UI reads. */
export type MemoryNode = {
  id: string;
  label: string;
  kind: MemoryNodeKind;
  createdAt: string;
  source: string;
  /** Full memory text; the label is its first line. */
  text?: string;
};

export type MemoryEdge = {
  id: string;
  a: string;
  b: string;
  strength: number;
  isInsight?: boolean;
  insightText?: string | null;
};

/**
 * Optional typed view data for synthetic previews. The desktop build has no
 * memory store, so production renders without this prop: the pane keeps the
 * full Swift anatomy but shows an explicit store-unavailable status instead
 * of a fabricated empty brain.
 */
export type MemoryViewData = { nodes: MemoryNode[]; edges?: MemoryEdge[] };

export function Memory({ data }: { data?: MemoryViewData | null }) {
  const { lang, t } = useLanguage();
  const [search, setSearch] = useState("");
  const [searchExpanded, setSearchExpanded] = useState(false);
  const [hiddenKinds, setHiddenKinds] = useState<Set<MemoryNodeKind>>(new Set());
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const unavailable = !data;

  const nodes = useMemo(() => data?.nodes ?? [], [data]);
  const textById = useMemo(() => {
    const map = new Map<string, string>();
    for (const node of nodes) map.set(node.id, node.text ?? "");
    return map;
  }, [nodes]);
  const edges = useMemo<SimEdge[]>(() => {
    if (data?.edges) {
      return data.edges.map((edge) => ({
        id: edge.id, a: edge.a, b: edge.b, strength: edge.strength,
        isInsight: edge.isInsight ?? false, insightText: edge.insightText ?? null,
      }));
    }
    return buildBaselineEdges(nodes, (id) => textById.get(id) ?? "");
  }, [data, nodes, textById]);
  const dataKey = useMemo(() => JSON.stringify([nodes.map((node) => node.id), edges.map((edge) => edge.id)]), [nodes, edges]);

  const layout = useMemo(() => new MemoryLayout(), []);

  const kindCounts = useMemo(() => {
    const counts = new Map<MemoryNodeKind, number>();
    for (const node of nodes) counts.set(node.kind, (counts.get(node.kind) ?? 0) + 1);
    return counts;
  }, [nodes]);

  const visibleNodes = nodes.filter((node) => !hiddenKinds.has(node.kind));
  const selected = selectedId ? nodes.find((node) => node.id === selectedId) ?? null : null;
  const touching = selectedId ? edges.filter((edge) => edge.a === selectedId || edge.b === selectedId) : [];
  const linkedNodes = touching
    .map((edge) => nodes.find((node) => node.id === (edge.a === selectedId ? edge.b : edge.a)))
    .filter((node): node is MemoryNode => node !== undefined && !hiddenKinds.has(node.kind));
  const insightLines = touching
    .filter((edge) => edge.isInsight)
    .map((edge) => edge.insightText)
    .filter((line): line is string => Boolean(line));

  function closeSearch() {
    setSearch("");
    setSearchExpanded(false);
    searchRef.current?.blur();
  }

  function toggleKind(kind: MemoryNodeKind) {
    setHiddenKinds((current) => {
      const next = new Set(current);
      if (next.has(kind)) next.delete(kind);
      else next.add(kind);
      return next;
    });
  }

  const matchesQuery = useCallback((id: string) => {
    const node = nodes.find((candidate) => candidate.id === id);
    return nodeMatches(`${textById.get(id) ?? ""} ${node?.label ?? ""}`, search);
  }, [nodes, search, textById]);

  const unavailableReason = t("localUi.gapUnavailableAction");

  return (
    <div className="local-ui-screen">
      <header className="local-ui-header local-ui-memory-header">
        <TitlePill>{t("localUi.memoryTitle")}</TitlePill>
        <div className="local-ui-memory-actions">
          <RoundButton name="search" label={t("localUi.memorySearch")} disabled={unavailable}
            disabledReason={unavailableReason}
            onClick={() => {
              if (searchExpanded) closeSearch();
              else {
                setSearchExpanded(true);
                searchRef.current?.focus();
              }
            }} />
          <GlassPillButton label={t("localUi.memoryConnectDots")} disabled
            disabledReason={t("localUi.gapConnectDots")} />
        </div>
      </header>
      <div className="local-ui-scroll local-ui-memory-body">
        {searchExpanded && (
          <input ref={searchRef} type="text" className="local-ui-search-field"
            placeholder={t("localUi.memorySearch")} aria-label={t("localUi.memorySearch")} value={search}
            onChange={(event) => setSearch(event.currentTarget.value)}
            onKeyDown={(event) => { if (event.key === "Escape") closeSearch(); }} />
        )}
        <div className="local-ui-filters" role="group" aria-label={t("localUi.memoryFilterGroup")}>
          <button type="button" className="local-ui-filter-pill" aria-pressed={hiddenKinds.size === 0}
            onClick={() => setHiddenKinds(new Set())}>
            {nodes.length > 0 ? `${t("localUi.memoryFilterAll")} ${nodes.length}` : t("localUi.memoryFilterAll")}
          </button>
          {NODE_KINDS.map((kind) => {
            const hidden = hiddenKinds.has(kind);
            const count = kindCounts.get(kind) ?? 0;
            const label = localized(t(`localUi.memoryKind.${kind}`), {});
            return (
              <button key={kind} type="button" className="local-ui-filter-pill" data-hidden={hidden || undefined}
                aria-pressed={!hidden && hiddenKinds.size > 0} title={hidden ? t("localUi.memoryShowKind") : t("localUi.memoryHideKind")}
                onClick={() => toggleKind(kind)}>
                {nodes.length > 0 ? `${label} ${count}` : label}
              </button>
            );
          })}
        </div>
        <div className="local-ui-memory-graph" data-testid="memory-graph"
          onContextMenu={unavailable || nodes.length === 0 ? undefined : (event) => {
            event.preventDefault();
            setMenu({
              x: event.clientX, y: event.clientY,
              items: graphMenuItems(t, edges.length, () => layout.reheat(1)),
            });
          }}>
          {unavailable ? (
            <div className="local-ui-memory-empty">
              <span className="local-ui-memory-unavailable-icon"><LocalSymbol name="heart.text.square" size={26} /></span>
              <p className="local-ui-memory-empty-title">{t("localUi.memoryUnavailableTitle")}</p>
              <p className="local-ui-memory-empty-hint">{t("localUi.memoryUnavailableHint")}</p>
            </div>
          ) : nodes.length === 0 ? (
            <div className="local-ui-memory-empty">
              <div className="local-ui-kind-dots" aria-hidden="true">
                {NODE_KINDS.map((kind) => <span key={kind} className="local-ui-kind-dot" data-kind={kind} />)}
              </div>
              <p className="local-ui-memory-empty-title">{t("localUi.memoryEmptyTitle")}</p>
              <p className="local-ui-memory-empty-hint">{t("localUi.memoryEmptyHint")}</p>
              <button type="button" className="local-ui-link-button" disabled title={t("localUi.gapMemoryStore")}
                aria-description={t("localUi.gapMemoryStore")}>
                <LocalSymbol name="arrow.triangle.2.circlepath" size={14} />
                <span>{t("localUi.memoryRefresh")}</span>
              </button>
            </div>
          ) : (
            <MemoryGraphCanvas layout={layout} nodes={visibleNodes} allNodes={nodes} edges={edges}
              hiddenKinds={hiddenKinds} selectedId={selectedId} onSelect={setSelectedId} search={search}
              dataKey={dataKey} matches={matchesQuery} />
          )}
          {selected && (
            <aside className="local-ui-memory-card" aria-label={selected.label}
              onContextMenu={(event) => {
                event.preventDefault();
                event.stopPropagation();
                setMenu({
                  x: event.clientX, y: event.clientY,
                  items: cardMenuItems(t, selected, linkedNodes, insightLines.length,
                    () => { void navigator.clipboard?.writeText(memoryText(selected)).catch(() => {}); },
                    setSelectedId, () => setSelectedId(null)),
                });
              }}>
              <div className="local-ui-memory-card-head">
                <img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-20" src={sidebarMemoryGlyph} />
                <div className="local-ui-memory-card-lede">
                  <h4 className="local-ui-memory-card-title">{memoryTitle(selected)}</h4>
                  <p className="local-ui-detail-text">{rememberedLabel(selected.createdAt, lang, t)}</p>
                </div>
              </div>
              {memoryBody(selected) && <p className="local-ui-memory-card-body">{memoryBody(selected)}</p>}
              <div className="local-ui-memory-fields">
                <Field label={t("localUi.memoryCardKind")} value={localized(t(`localUi.memoryKind.${selected.kind}`), {})} />
                {selected.source && <Field label={t("localUi.memoryCardFrom")} value={sourceLabel(selected.source, t)} />}
                {linkedNodes.length > 0 && (
                  <div className="local-ui-memory-field">
                    <span className="local-ui-field-label">{t("localUi.memoryLinkedTo")}</span>
                    <span className="local-ui-linked-names">
                      {linkedNodes.map((node, index) => (
                        <span key={node.id}>
                          {index > 0 && ", "}
                          <button type="button" className="local-ui-linked-link" onClick={() => setSelectedId(node.id)}>
                            {node.label}
                          </button>
                        </span>
                      ))}
                    </span>
                  </div>
                )}
                {insightLines.length > 0 && (
                  <div className="local-ui-memory-field">
                    <span className="local-ui-field-label">{t("localUi.memoryLinkedInsights")}</span>
                    <span className="local-ui-memory-card-body">{insightLines.join("\n\n")}</span>
                  </div>
                )}
              </div>
            </aside>
          )}
        </div>
      </div>
      {menu && <ContextMenu {...menu} onClose={() => setMenu(null)} />}
    </div>
  );
}

/** A leading Markdown paragraph is the card title; the remainder is the body. */
function memoryTitle(node: MemoryNode): string {
  return splitMemoryText(node)[0];
}

function memoryBody(node: MemoryNode): string | null {
  return splitMemoryText(node)[1];
}

function splitMemoryText(node: MemoryNode): [string, string | null] {
  const text = (node.text ?? "").trim() || node.label;
  const paragraphs = text.split(/\n{2,}/);
  const first = paragraphs[0] ?? text;
  if (paragraphs.length <= 1) return [first, null];
  const body = paragraphs.slice(1).join("\n\n").trim();
  return [first, body || null];
}

function memoryText(node: MemoryNode): string {
  return (node.text ?? "").trim() || node.label;
}

function rememberedLabel(iso: string, lang: Language, t: Translate): string {
  const date = new Date(iso);
  if (isSameDay(date, new Date())) return t("localUi.memoryRememberedToday");
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  if (isSameDay(date, yesterday)) return t("localUi.memoryRememberedYesterday");
  return localized(t("localUi.memoryRememberedOn"), { date: monthDay(date, lang) });
}

function sourceLabel(source: string, t: Translate): string {
  switch (source) {
    case "chat": return t("localUi.memorySourceChat");
    case "meeting": return t("localUi.memorySourceMeeting");
    case "brain": return t("localUi.memorySourceBrain");
    case "manual": return t("localUi.memorySourceManual");
    case "membase": return t("localUi.memorySourceMembase");
    case "obsidian": return t("localUi.memorySourceObsidian");
    case "session": return t("localUi.memorySourceMeetingNote");
    default: return source;
  }
}

function Field({ label, value }: { label: string; value: string }) {
  return (
    <div className="local-ui-memory-field">
      <span className="local-ui-field-label">{label}</span>
      <span className="local-ui-field-value">{value}</span>
    </div>
  );
}

type MenuItem = {
  label: string;
  onSelect?: () => void;
  disabled?: boolean;
  disabledReason?: string;
  heading?: boolean;
  destructive?: boolean;
};

type MenuState = { x: number; y: number; items: MenuItem[] };

function graphMenuItems(t: Translate, links: number, rearrange: () => void): MenuItem[] {
  return [
    { label: localized(t("localUi.memoryLinksCount"), { count: String(links) }), heading: true },
    { label: t("localUi.memoryRearrange"), onSelect: rearrange },
  ];
}

function cardMenuItems(t: Translate, node: MemoryNode, linkedNodes: MemoryNode[], insightCount: number,
  copy: () => void, select: (id: string) => void, close: () => void): MenuItem[] {
  const items: MenuItem[] = [{ label: t("localUi.memoryCopy"), onSelect: copy }];
  if (linkedNodes.length > 0 || insightCount > 0) {
    items.push({ label: t("localUi.memoryLinkedThoughts"), heading: true });
    for (const linked of linkedNodes) items.push({ label: linked.label, onSelect: () => select(linked.id) });
  }
  items.push({ label: t("localUi.memoryClose"), onSelect: close });
  if (node.kind !== "session") {
    items.push({ label: t("localUi.memoryForget"), destructive: true, disabled: true,
      disabledReason: t("localUi.gapForget") });
  }
  return items;
}

function ContextMenu({ x, y, items, onClose }: MenuState & { onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    function onPointerDown(event: PointerEvent) {
      if (ref.current && !ref.current.contains(event.target as Node)) onClose();
    }
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") onClose();
    }
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [onClose]);
  return (
    <div ref={ref} className="local-ui-context-menu" role="menu" style={{ left: x, top: y }}>
      {items.map((item, index) => item.heading
        ? <span key={index} className="local-ui-context-heading" role="presentation">{item.label}</span>
        : (
          <button key={index} type="button" role="menuitem" className="local-ui-context-item"
            data-destructive={item.destructive || undefined} title={item.disabled ? item.disabledReason : undefined}
            aria-description={item.disabled ? item.disabledReason : undefined}
            disabled={item.disabled} onClick={() => { item.onSelect?.(); onClose(); }}>
            {item.label}
          </button>
        ))}
    </div>
  );
}

type CanvasProps = {
  layout: MemoryLayout;
  /** Full node list (unfiltered) so the layout loads before the first draw. */
  allNodes: MemoryNode[];
  nodes: { id: string; label: string; kind: MemoryNodeKind }[];
  edges: SimEdge[];
  hiddenKinds: Set<MemoryNodeKind>;
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  search: string;
  dataKey: string;
  matches: (id: string) => boolean;
};

function themeColor(name: string, fallback: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return value || fallback;
}

function MemoryGraphCanvas({ layout, nodes, allNodes, edges, hiddenKinds, selectedId, onSelect, search, dataKey, matches }: CanvasProps) {
  const matchesRef = useRef(matches);
  matchesRef.current = matches;
  const { t } = useLanguage();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const frame = useRef<number | null>(null);
  const stateRef = useRef({ offset: { x: 0, y: 0 }, zoom: 1 });
  const dragRef = useRef<{ x: number; y: number; base: { x: number; y: number } } | null>(null);

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
    }
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, width, height);
    const ink = themeColor("--ink", "#101113");
    const bg = themeColor("--bg", "#ffffff");
    const dim = themeColor("--dim", "#4a4e57");
    const o1 = themeColor("--o1", "#b8400c");
    const { offset, zoom } = stateRef.current;
    const scale = zoom;
    const center = { x: width / 2, y: height / 2 };
    const screenPoint = (x: number, y: number) => ({
      x: (x - center.x) * scale + center.x + offset.x,
      y: (y - center.y) * scale + center.y + offset.y,
    });
    const positions = new Map(layout.nodes.map((node) => [node.id, screenPoint(node.x, node.y)]));
    const hasSearch = search.trim() !== "";
    const visible = layout.nodes.filter((node) => !hiddenKinds.has(node.kind));
    const labeled = labeledNodeIds(visible, layout, selectedId, hasSearch);
    ctx.lineWidth = 1.5;
    for (const edge of edges) {
      const a = positions.get(edge.a);
      const b = positions.get(edge.b);
      if (!a || !b) continue;
      const dimmed = hasSearch && !(matchesRef.current(edge.a) || matchesRef.current(edge.b));
      ctx.globalAlpha = (dimmed ? 0.28 : 1) * (edge.isInsight ? 1 : 0.16);
      ctx.strokeStyle = edge.isInsight ? o1 : ink;
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }
    for (const node of visible) {
      const centerAt = positions.get(node.id);
      if (!centerAt) continue;
      const matched = !hasSearch || matchesRef.current(node.id);
      const radius = layout.radius(node, width, height) * zoom;
      ctx.globalAlpha = hasSearch && !matched ? 0.28 : 1;
      ctx.fillStyle = kindColor(node.kind, ink, dim, o1);
      ctx.beginPath();
      ctx.arc(centerAt.x, centerAt.y, radius, 0, 2 * Math.PI);
      ctx.fill();
      const isSelected = node.id === selectedId;
      const strokeWidth = isSelected ? 2 : 3;
      ctx.globalAlpha = 1;
      ctx.lineWidth = strokeWidth;
      ctx.strokeStyle = isSelected ? withAlpha(ink, 0.9) : bg;
      ctx.beginPath();
      ctx.arc(centerAt.x, centerAt.y, radius + strokeWidth / 2, 0, 2 * Math.PI);
      ctx.stroke();
      if (labeled.has(node.id)) {
        const large = node.degree >= 1 / 3 || isSelected;
        const label = node.label.length > 28 ? `${node.label.slice(0, 28)}…` : node.label;
        ctx.font = `${large ? 600 : 500} ${large ? 13 : 12}px "Plus Jakarta Sans", "Pretendard", system-ui, sans-serif`;
        ctx.globalAlpha = 1;
        ctx.fillStyle = node.degree > 0 || isSelected ? ink : dim;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText(label, centerAt.x + radius + 7, centerAt.y);
      }
    }
    ctx.globalAlpha = 1;
    for (const firing of layout.firings) {
      const edge = edges.find((candidate) => candidate.id === firing.edgeId);
      const from = edge && positions.get(edge.a);
      const to = edge && positions.get(edge.b);
      if (!from || !to) continue;
      const progress = layout.firingProgress(firing);
      ctx.fillStyle = o1;
      ctx.beginPath();
      ctx.arc(from.x + (to.x - from.x) * progress, from.y + (to.y - from.y) * progress, 2, 0, 2 * Math.PI);
      ctx.fill();
    }
  }, [edges, hiddenKinds, layout, search, selectedId]);

  // Layout must be loaded before any draw, in this component (child effects run
  // before the parent's, which previously left the first frames empty).
  useEffect(() => {
    layout.load(allNodes, edges);
  }, [layout, dataKey, allNodes, edges]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || canvas.getContext("2d") === null) return;
    let stopped = false;
    const observerRef: { current: ResizeObserver | null } = { current: null };
    const step = () => {
      if (stopped) return;
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      if (!layout.isSettled) for (let i = 0; i < 3; i++) layout.tick(width, height);
      draw();
      frame.current = requestAnimationFrame(step);
    };
    // Paint synchronously once: WebKit can suppress requestAnimationFrame for
    // occluded or non-frontmost windows, so waiting for the first frame can
    // leave the canvas permanently blank. A size change repaints directly too.
    draw();
    if (typeof ResizeObserver !== "undefined") {
      observerRef.current = new ResizeObserver(() => draw());
      observerRef.current.observe(canvas);
    }
    frame.current = requestAnimationFrame(step);
    return () => {
      stopped = true;
      if (frame.current !== null) cancelAnimationFrame(frame.current);
      observerRef.current?.disconnect();
    };
  }, [draw, layout, dataKey]);

  function labeledNodeIds(visible: MemoryLayout["nodes"], currentLayout: MemoryLayout,
    selected: string | null, hasSearch: boolean): Set<string> {
    if (visible.length <= 20) return new Set(visible.map((node) => node.id));
    const ranked = [...visible].sort((a, b) => (a.degree === b.degree ? (a.id < b.id ? -1 : 1) : b.degree - a.degree));
    const ids = new Set(ranked.slice(0, 4).map((node) => node.id));
    if (selected) {
      ids.add(selected);
      for (const edge of currentLayout.edges) {
        if (edge.a === selected || edge.b === selected) {
          ids.add(edge.a);
          ids.add(edge.b);
        }
      }
    }
    if (hasSearch) {
      for (const node of visible) {
        if (matchesRef.current(node.id)) ids.add(node.id);
      }
    }
    return ids;
  }

  function kindColor(kind: MemoryNodeKind, ink: string, dim: string, o1: string): string {
    switch (kind) {
      case "user": return "#4c6fc0";
      case "preference": case "fact": return dim;
      case "project": return themeColor("--ember", "#e8590c");
      case "insight": return o1;
      case "session": return ink;
    }
  }

  function withAlpha(hexOrVar: string, alpha: number): string {
    if (hexOrVar.startsWith("#") && hexOrVar.length === 7) {
      const r = parseInt(hexOrVar.slice(1, 3), 16);
      const g = parseInt(hexOrVar.slice(3, 5), 16);
      const b = parseInt(hexOrVar.slice(5, 7), 16);
      return `rgba(${r}, ${g}, ${b}, ${alpha})`;
    }
    return hexOrVar;
  }

  function pickNode(clientX: number, clientY: number): string | null {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const point = { x: clientX - rect.left, y: clientY - rect.top };
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const { offset, zoom } = stateRef.current;
    const center = { x: width / 2, y: height / 2 };
    let closest: { id: string; distance: number } | null = null;
    for (const node of layout.nodes) {
      if (hiddenKinds.has(node.kind)) continue;
      const cx = (node.x - center.x) * zoom + center.x + offset.x;
      const cy = (node.y - center.y) * zoom + center.y + offset.y;
      const distance = Math.hypot(cx - point.x, cy - point.y);
      if (distance <= layout.radius(node, width, height) * zoom + 14
        && (closest === null || distance < closest.distance)) {
        closest = { id: node.id, distance };
      }
    }
    return closest?.id ?? null;
  }

  return (
    <>
      <canvas ref={canvasRef} className="local-ui-memory-canvas" aria-label={t("localUi.memoryGraphA11y")}
        role="img" onClick={(event) => onSelect(pickNode(event.clientX, event.clientY))}
        onPointerDown={(event) => {
          dragRef.current = { x: event.clientX, y: event.clientY, base: { ...stateRef.current.offset } };
        }}
        onPointerMove={(event) => {
          const drag = dragRef.current;
          if (!drag) return;
          stateRef.current.offset = {
            x: drag.base.x + (event.clientX - drag.x),
            y: drag.base.y + (event.clientY - drag.y),
          };
        }}
        onPointerUp={() => { dragRef.current = null; }}
        onPointerLeave={() => { dragRef.current = null; }}
        onWheel={(event) => {
          const factor = event.ctrlKey || event.metaKey ? Math.exp(-event.deltaY * 0.01) : Math.exp(-event.deltaY * 0.002);
          const next = Math.min(Math.max(stateRef.current.zoom * factor, 0.5), 2.5);
          stateRef.current.zoom = next;
        }}
      />
      <ul className="local-ui-visually-hidden" aria-label={t("localUi.memoryGraphA11y")}>
        {nodes.map((node) => (
          <li key={node.id}>
            <button type="button" onClick={() => onSelect(node.id)}>{node.label}</button>
          </li>
        ))}
      </ul>
    </>
  );
}

