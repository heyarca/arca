import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, MouseEvent as ReactMouseEvent, PointerEvent as ReactPointerEvent, RefObject } from "react";
import type { DesktopData, ThreadOverlap, WorldAgent, WorldDepartment } from "../data/contract";
import { agentMark, lots, modelPin, modelShort, STATE_KEYS } from "../data/worldAgents";
import type { Lot } from "../data/worldAgents";
import { clampView, DESK, fitView, hopFor, officePlan, project, spotOf, TILT, TURN, zoomAt } from "../data/worldOffice";
import type { Office, Spot, View } from "../data/worldOffice";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { ArcaPet } from "./ArcaPet";
import { MiniArca, WorldTints } from "./MiniArca";
import { ProviderLogo } from "./ModelPicker";
import { AgentChat } from "./WorldAgentChat";
import "../styles/world-floor.css";

// World: the office seen from above, the whole screen. A CSS 3D scene (no canvas, no 3D library): the
// floor is one element tilted by the camera, desks and walls are little boxes of three shaded faces,
// and every Arca is the same character art standing up toward the viewer, as a real button. So it
// costs nothing while still (the browser only repaints what moves), reads and clicks like the rest of
// the app, and is testable without WebGL. Drag pans, the wheel or a pinch zooms, a double click fits.
// Clicking an Arca opens a small chat window next to it.

const ROLE_KEYS: Record<WorldAgent["role"], StringKey> = {
  builder: "worldRoleBuilder", reviewer: "worldRoleReviewer", content: "worldRoleContent", researcher: "worldRoleResearcher", ops: "worldRoleOps",
};
const TALLY: WorldAgent["status"][] = ["working", "approval", "failed"];

const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const distance = (a: { x: number; y: number }, b: { x: number; y: number }) => Math.hypot(a.x - b.x, a.y - b.y);
const px = (value: number) => `${Math.round(value * 10) / 10}px`;
/** Stands an element up at a floor point, facing the viewer (undoes the camera's turn and tilt). */
const standAt = (x: number, y: number): CSSProperties => ({ transform: `translate3d(${px(x)}, ${px(y)}, 0) rotateZ(${-TURN}deg) rotateX(${-TILT}deg)` });
const onFloor = (x: number, y: number, w: number, d: number, z = 0): CSSProperties => ({ left: px(x), top: px(y), width: px(w), height: px(d), ...(z ? { transform: `translateZ(${z}px)` } : {}) });

/** Paused while the page is hidden or the floor is off screen. */
export function usePaused(target: RefObject<Element | null>) {
  const [hidden, setHidden] = useState(() => typeof document !== "undefined" && document.visibilityState === "hidden");
  const [away, setAway] = useState(false);
  useEffect(() => {
    const update = () => setHidden(document.visibilityState === "hidden");
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
  useEffect(() => {
    const node = target.current;
    if (!node || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => setAway(!entry?.isIntersecting));
    observer.observe(node);
    return () => observer.disconnect();
  }, [target]);
  return hidden || away;
}

/** The viewport's size in px (960 x 640 where nothing can be measured). */
function useSize(target: RefObject<HTMLElement | null>) {
  const [size, setSize] = useState({ w: 960, h: 640 });
  useLayoutEffect(() => {
    const node = target.current;
    if (!node) return;
    const read = () => {
      const w = Math.round(node.clientWidth), h = Math.round(node.clientHeight);
      if (w > 0 && h > 0) setSize((was) => (Math.abs(was.w - w) < 2 && Math.abs(was.h - h) < 2 ? was : { w, h }));
    };
    read();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(read);
    observer.observe(node);
    return () => observer.disconnect();
  }, [target]);
  return size;
}

type Hop = { ms: number; hops: number };

/**
 * Who hops, and when. An agent that changes spot (desk to lounge and back) or arrives after the floor
 * opened hops there; my Arca hops to the desk of anyone who starts working, then back. Nothing hops
 * under reduced motion, and agents already on the floor when it opens do not.
 */
function useHops(agents: readonly WorldAgent[], office: Office) {
  const before = useRef<Map<string, { spot: string; status: WorldAgent["status"]; x: number; y: number }> | null>(null);
  const timers = useRef(new Set<number>());
  const [hopping, setHopping] = useState<Record<string, Hop>>({});
  const [captain, setCaptain] = useState<{ x: number; y: number } | null>(null);
  const [captainHop, setCaptainHop] = useState<Hop | null>(null);
  const fresh = before.current && before.current.size > 0 ? agents.filter((a) => !before.current!.has(a.id)).map((a) => a.id) : [];
  const later = (ms: number, run: () => void) => { const id = window.setTimeout(() => { timers.current.delete(id); run(); }, ms); timers.current.add(id); };
  useEffect(() => () => timers.current.forEach((id) => window.clearTimeout(id)), []);
  useLayoutEffect(() => {
    const was = before.current;
    before.current = new Map(agents.map((a) => [a.id, { spot: spotOf(a.status), status: a.status, x: office.spots[a.id]?.x ?? 0, y: office.spots[a.id]?.y ?? 0 }]));
    if (!was || was.size === 0 || still()) return;
    const moved: Record<string, Hop> = {};
    let dispatch: Spot | undefined;
    for (const agent of agents) {
      const spot = office.spots[agent.id], old = was.get(agent.id);
      if (!spot) continue;
      if (!old) moved[agent.id] = hopFor(distance(office.captain, spot));
      else if (old.spot !== spotOf(agent.status)) moved[agent.id] = hopFor(distance(spot, old));
      if (agent.status === "working" && old?.status !== "working") dispatch ??= spot;
    }
    for (const [id, hop] of Object.entries(moved)) {
      setHopping((now) => ({ ...now, [id]: hop }));
      later(hop.ms + 150, () => setHopping((now) => Object.fromEntries(Object.entries(now).filter(([key]) => key !== id))));
    }
    if (dispatch) {
      const to = { x: dispatch.x - 34, y: dispatch.y + DESK.d + 16 };
      const out = hopFor(distance(office.captain, to));
      setCaptain(to);
      setCaptainHop(out);
      later(out.ms + 1100, () => { setCaptain(null); setCaptainHop(out); later(out.ms + 150, () => setCaptainHop(null)); });
      later(out.ms + 150, () => setCaptainHop(null));
    }
  }, [agents, office]);
  return { hopping, fresh: new Set(fresh), captain, captainHop };
}

/** A box on the floor: its top and the two faces the camera sees, plus a soft shadow under it. */
function Box({ x, y, w, d, h, kind, on }: { x: number; y: number; w: number; d: number; h: number; kind: string; on?: boolean }) {
  return <>
    <i className="iso-shadow" data-kind={kind} style={onFloor(x + 2, y + 4, w + 2, d + 2)} />
    <span className="iso-box" data-kind={kind} data-on={on || undefined} style={onFloor(x, y, w, d)}>
      <i className="iso-top" style={{ transform: `translateZ(${h}px)` }} />
      <i className="iso-front" style={{ top: px(d), width: px(w), height: px(h) }} />
      <i className="iso-side" style={{ left: px(w), width: px(h), height: px(d) }} />
    </span>
  </>;
}

/** A desk with a small monitor at its left end (the Arca stands behind the right half). */
function DeskView({ x, y, on }: { x: number; y: number; on: boolean }) {
  return <>
    <Box kind="desk" x={x} y={y} w={DESK.w} d={DESK.d} h={DESK.h} />
    <span className="iso-lift" style={{ transform: `translateZ(${DESK.h}px)` }}>
      <Box kind="laptop" x={x + 4} y={y + 13} w={12} d={8} h={1.2} />
      <Box kind="screen" x={x + 4} y={y + 4} w={12} d={2} h={10} on={on} />
    </span>
  </>;
}

/** A low-poly plant: a pot and a few leaves standing up toward the viewer. */
function Plant({ x, y }: { x: number; y: number }) {
  return <>
    <Box kind="pot" x={x} y={y} w={14} d={14} h={12} />
    <span className="iso-stand plant" style={standAt(x + 7, y + 7)} aria-hidden="true">
      <svg viewBox="0 0 40 48" width="30" height="36"><path d="M20 46 C18 34 8 30 6 18 C14 20 19 28 20 38 Z" /><path d="M20 46 C22 30 32 26 34 12 C25 16 21 26 20 38 Z" />
        <path className="plant-mid" d="M20 44 C17 30 20 14 20 4 C24 14 23 30 20 44 Z" /></svg>
    </span>
  </>;
}

function Agent({ agent, spot, from, hop, entering, selected, onSelect, onHover, clash }: {
  agent: WorldAgent; spot: Spot; from: { x: number; y: number }; hop?: Hop; entering: boolean; selected: boolean;
  onSelect: (id: string, node: HTMLButtonElement) => void; onHover: (id: string | null) => void;
  /** The other agent it collides with (same folder or file), by title. */
  clash?: string;
}) {
  const { t } = useLanguage();
  const [arrived, setArrived] = useState(!entering);
  useEffect(() => {
    if (arrived) return;
    const id = requestAnimationFrame(() => requestAnimationFrame(() => setArrived(true)));
    return () => cancelAnimationFrame(id);
  }, [arrived]);
  const at = arrived ? spot : from;
  const label = `${agent.title}, ${t(ROLE_KEYS[agent.role])}, ${t(STATE_KEYS[agent.status])}${agent.model ? `, ${modelShort(agent.model)}` : ""}${clash ? `, ${t("worldOverlapWith").replace("{title}", clash)}` : ""}`;
  const motion = hop ? { "--hop-ms": `${hop.ms}ms`, "--hops": hop.hops } as CSSProperties : undefined;
  return <>
    <i className="agent-ground" data-status={agent.status} data-selected={selected || undefined} style={{ ...motion, transform: `translate3d(${px(at.x)}, ${px(at.y)}, .6px)` }} />
    <button type="button" className="agent" data-id={agent.id} data-sub={agent.parentId ? "" : undefined} data-hopping={hop ? "" : undefined} data-selected={selected || undefined}
      data-at={spot.at} aria-label={label} aria-expanded={selected} aria-haspopup="dialog" style={{ ...motion, ...standAt(at.x, at.y) }}
      onClick={(event) => onSelect(agent.id, event.currentTarget)} onPointerEnter={() => onHover(agent.id)} onPointerLeave={() => onHover(null)}
      onFocus={() => onHover(agent.id)} onBlur={() => onHover(null)}>
      <span className="agent-figure"><MiniArca agent={agent} /></span>
      <span className="agent-tag" aria-hidden="true">{agent.title || t("worldUntitled")}</span>
    </button>
  </>;
}

/** The floor: the office, a tally of who is busy, and the chat window of the selected Arca. */
export function WorldFloor({ departments, data, onOpen, overlaps, label, onPaused, hint }: {
  departments: readonly WorldDepartment[];
  /** Where the chat window reads and sends; without it a click only selects. */
  data?: DesktopData;
  onOpen?: (id: string) => void;
  /** Pairs of threads that collide (`GET /v3/chat/map`); drawn as a dashed line between the two agents. */
  overlaps?: readonly ThreadOverlap[];
  /** The scene's accessible name. */
  label?: string;
  /** Reports when the floor is hidden or off screen, so the caller can stop reading. */
  onPaused?: (paused: boolean) => void;
  /** One line over an empty office. */
  hint?: string;
}) {
  const { t } = useLanguage();
  const root = useRef<HTMLDivElement>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const paused = usePaused(root);
  useEffect(() => onPaused?.(paused), [paused, onPaused]);
  const size = useSize(viewport);
  // Departments keep the place they first took, so a busy one does not make the others shuffle.
  const order = useRef<string[]>([]);
  const floor = useMemo(() => lots(departments), [departments]);
  const placed = useMemo((): Lot[] => {
    for (const lot of floor.lots) if (!order.current.includes(lot.id)) order.current.push(lot.id);
    return [...floor.lots].sort((a, b) => order.current.indexOf(a.id) - order.current.indexOf(b.id));
  }, [floor]);
  const office = useMemo(() => officePlan(placed), [placed]);
  const everyone = useMemo(() => placed.flatMap((lot) => lot.agents), [placed]);
  const { hopping, fresh, captain, captainHop } = useHops(everyone, office);
  const fit = useMemo(() => fitView(office, size.w, size.h), [office, size]);
  const [moved, setMoved] = useState<View | null>(null);
  const view = moved ?? fit;
  const [selected, setSelected] = useState<string | null>(null);
  const [hover, setHover] = useState<string | null>(null);
  /** Where a floor point is on screen, `rise` px of standing figure above it (figures face the viewer, so it scales with zoom only). */
  const screenOf = (spot: { x: number; y: number }, rise: number) => {
    const p = project(office, spot.x, spot.y);
    return { x: size.w / 2 + view.x + p.x * view.zoom, y: size.h / 2 + view.y + (p.y - rise) * view.zoom };
  };
  const anchor = useRef<HTMLButtonElement | null>(null);
  const chosen = everyone.find((a) => a.id === selected) ?? null;
  useEffect(() => { if (selected && !chosen) setSelected(null); }, [selected, chosen]);

  // Pan by dragging the floor; a press that barely moves is a click (on an Arca, or on empty floor to deselect).
  const drag = useRef<{ x: number; y: number; from: View; moved: boolean } | null>(null);
  const dragged = useRef(false);
  const onPointerDown = (event: ReactPointerEvent) => {
    if (event.button !== 0 || (event.target as Element).closest(".agent-chat")) return;
    drag.current = { x: event.clientX, y: event.clientY, from: view, moved: false };
    dragged.current = false;
  };
  useEffect(() => {
    const move = (event: PointerEvent) => {
      const at = drag.current;
      if (!at) return;
      const dx = event.clientX - at.x, dy = event.clientY - at.y;
      if (!at.moved && Math.hypot(dx, dy) < 4) return;
      at.moved = dragged.current = true;
      setMoved(clampView({ ...at.from, x: at.from.x + dx, y: at.from.y + dy }, size.w, size.h));
    };
    const up = () => { drag.current = null; };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); window.removeEventListener("pointercancel", up); };
  }, [size]);
  // Wheel and trackpad pinch (Chromium sends it as a ctrl+wheel, WebKit as gesture events) zoom about the pointer.
  const viewRef = useRef(view);
  viewRef.current = view;
  useEffect(() => {
    const node = viewport.current;
    if (!node) return;
    const about = (clientX: number, clientY: number) => {
      const box = node.getBoundingClientRect();
      return { x: clientX - box.left - box.width / 2, y: clientY - box.top - box.height / 2 };
    };
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      const factor = Math.exp(-event.deltaY * (event.ctrlKey ? 0.012 : 0.0018));
      setMoved(clampView(zoomAt(viewRef.current, factor, about(event.clientX, event.clientY), fit), size.w, size.h));
    };
    let start = 1;
    const gestureStart = (event: Event) => { event.preventDefault(); start = viewRef.current.zoom; };
    const gesture = (event: Event) => {
      event.preventDefault();
      const e = event as Event & { scale: number; clientX: number; clientY: number };
      setMoved(clampView(zoomAt(viewRef.current, (start * e.scale) / viewRef.current.zoom, about(e.clientX, e.clientY), fit), size.w, size.h));
    };
    node.addEventListener("wheel", wheel, { passive: false });
    node.addEventListener("gesturestart", gestureStart);
    node.addEventListener("gesturechange", gesture);
    return () => { node.removeEventListener("wheel", wheel); node.removeEventListener("gesturestart", gestureStart); node.removeEventListener("gesturechange", gesture); };
  }, [fit, size]);

  const select = useCallback((id: string, node: HTMLButtonElement) => {
    if (dragged.current) return;
    anchor.current = node;
    setSelected((now) => (now === id ? null : id));
  }, []);
  const close = useCallback(() => {
    const node = anchor.current;
    setSelected(null);
    node?.focus();
  }, []);
  const onFloorClick = (event: ReactMouseEvent) => {
    if (dragged.current || (event.target as Element).closest(".agent, .agent-chat")) return;
    setSelected(null);
  };

  const count = (status: WorldAgent["status"]) => everyone.filter((a) => a.status === status).length;
  const waiting = everyone.find((a) => a.status === "approval");
  const byId = new Map(everyone.map((a) => [a.id, a]));
  const pairs = (overlaps ?? []).filter(({ threads: [a, b] }) => office.spots[a] && office.spots[b]);
  const clashOf = new Map(pairs.flatMap(({ threads: [a, b] }) => [[a, byId.get(b)!.title], [b, byId.get(a)!.title]] as const));
  const home = captain ?? office.captain;
  const captainMotion = captainHop ? { "--hop-ms": `${captainHop.ms}ms`, "--hops": captainHop.hops } as CSSProperties : undefined;
  const camera = `translate(${px(view.x)}, ${px(view.y)}) scale(${view.zoom.toFixed(4)}) rotateX(${TILT}deg) rotateZ(${TURN}deg) translate(${px(-office.width / 2)}, ${px(-office.depth / 2)})`;
  const tally = TALLY.filter((status) => count(status) > 0);
  const { lounge } = office;
  return <div ref={root} className="world-floor" data-paused={paused || undefined}>
    <WorldTints />
    <div ref={viewport} className="iso-viewport" role={label ? "group" : undefined} aria-label={label}
      onPointerDown={onPointerDown} onClick={onFloorClick} onDoubleClick={(event) => { if (!(event.target as Element).closest(".agent, .agent-chat")) setMoved(null); }}>
      <div className="iso-camera" style={{ transform: camera }}>
        <span className="iso-slab"><Box kind="floor" x={0} y={0} w={office.width} d={office.depth} h={10} /></span>
        <Box kind="wall" x={-6} y={-6} w={office.width + 6} d={6} h={30} />
        <Box kind="wall" x={-6} y={0} w={6} d={office.depth} h={30} />
        {office.rooms.map((room) => <div key={room.id} className="room" role="region" aria-label={room.title ?? t("worldNoProject")}
          data-waiting={room.waiting || undefined} data-unlabeled={room.title ? undefined : ""} style={onFloor(room.x, room.y, room.w, room.d, 0.4)}>
          {room.title && <span className="room-label">{room.title}{room.hidden > 0 ? ` · ${t("worldMoreAgents").replace("{count}", String(room.hidden))}` : ""}</span>}
        </div>)}
        <i className="lounge-rug" style={onFloor(lounge.x, lounge.y, lounge.w, lounge.d, 0.4)} />
        {office.props.map((prop, i) => prop.kind === "plant" ? <Plant key={i} x={prop.x} y={prop.y} />
          : prop.kind === "mat" ? <i key={i} className="door-mat" style={onFloor(prop.x, prop.y, prop.w, prop.d, 0.5)} />
            : <Box key={i} kind={prop.kind} x={prop.x} y={prop.y} w={prop.w} d={prop.d} h={prop.kind === "sofa" ? 13 : 10} />)}
        {office.props.filter((prop) => prop.kind === "sofa").map((prop, i) => <Box key={`back${i}`} kind="sofa-back" x={prop.x} y={prop.y - 6} w={prop.w} d={7} h={22} />)}
        <DeskView x={office.captainDesk.x} y={office.captainDesk.y} on />
        {office.desks.map((desk) => <DeskView key={desk.id} x={desk.x} y={desk.y} on={desk.on} />)}
        {pairs.length > 0 && <svg className="overlap-lines" viewBox={`0 0 ${office.width} ${office.depth}`} style={onFloor(0, 0, office.width, office.depth, 1)} aria-hidden="true" focusable="false">
          {pairs.map(({ threads: [a, b] }) => {
            const from = office.spots[a]!, to = office.spots[b]!;
            return <line key={a + b} data-overlap={`${a}:${b}`} x1={from.x} y1={from.y} x2={to.x} y2={to.y} />;
          })}
        </svg>}
        <i className="agent-ground" data-status="captain" style={{ ...captainMotion, transform: `translate3d(${px(home.x)}, ${px(home.y)}, .6px)` }} />
        <span className="captain" data-hopping={captainHop ? "" : undefined} style={{ ...captainMotion, ...standAt(home.x, home.y) }}>
          <span className="captain-body"><ArcaPet size="card" mood={waiting ? "listening" : "idle"} /></span>
        </span>
        {everyone.map((agent) => <Agent key={agent.id} agent={agent} spot={office.spots[agent.id]!} from={office.captain} hop={hopping[agent.id]}
          entering={fresh.has(agent.id)} selected={selected === agent.id} onSelect={select} onHover={setHover} clash={clashOf.get(agent.id)} />)}
      </div>
    </div>
    <div className="iso-badges" aria-hidden="true">
      {everyone.map((agent) => {
        const beacon = agent.status === "approval" || agent.status === "failed";
        const pin = (agent.id === hover || agent.id === selected) && agent.model;
        if (!beacon && !pin) return null;
        const head = screenOf(office.spots[agent.id]!, 37);
        return <span key={agent.id} className="iso-badge" data-for={agent.id} style={{ transform: `translate(${px(head.x)}, ${px(head.y)}) scale(${Math.min(1, Math.max(0.6, view.zoom / 0.7)).toFixed(3)})` }}>
          {pin ? <span className="badge-pin"><ProviderLogo mark={agentMark(agent)} size={12} />{modelPin(agent.model)}</span>
            : <span className="beacon" data-kind={agent.status} />}
        </span>;
      })}
    </div>
    {(tally.length > 0 || floor.hiddenLots > 0) && <div className="floor-tally" role="group" aria-label={t("worldFloor")}>
      {tally.map((status) => status === "approval" && waiting
        ? <button key={status} type="button" className="floor-chip" data-kind={status}
          onClick={() => { anchor.current = viewport.current?.querySelector<HTMLButtonElement>(`.agent[data-id="${CSS.escape(waiting.id)}"]`) ?? null; setSelected(waiting.id); }}>
          <i />{t(STATE_KEYS[status])} <b>{count(status)}</b></button>
        : <span key={status} className="floor-chip" data-kind={status}><i />{t(STATE_KEYS[status])} <b>{count(status)}</b></span>)}
      {floor.hiddenLots > 0 && <span className="floor-chip" data-kind="more">{t("worldMoreLots").replace("{count}", String(floor.hiddenLots))}</span>}
    </div>}
    {hint && <p className="world-empty-hint">{hint}</p>}
    {chosen && <AgentChat key={chosen.id} agent={chosen} data={data} anchor={anchor} root={root} layout={`${view.x},${view.y},${view.zoom},${office.width},${office.depth}`}
      onOpen={onOpen} onClose={close} />}
  </div>;
}
