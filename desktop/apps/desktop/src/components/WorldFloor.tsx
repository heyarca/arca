import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, RefObject } from "react";
import type { ThreadOverlap, WorldAgent, WorldDepartment } from "../data/contract";
import { lots, modelShort } from "../data/worldAgents";
import type { Lot } from "../data/worldAgents";
import { hopFor, officeLayout, spotOf } from "../data/worldOffice";
import type { Office, Seat, Zone } from "../data/worldOffice";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { ArcaPet } from "./ArcaPet";
import { MiniArca, WorldTints } from "./MiniArca";
import "../styles/world-floor.css";

// World's floor: one shared, minimal office. Each project is a desk zone; my Arca, a "needs you" spot
// and a coffee corner are shared. Agents are little Arcas that sit where their status puts them and hop
// (one transform, a few squash-and-stretch hops) when it changes. The floor holds only {zone, agent,
// position, state}; what an agent said last comes from the daemon's row and is shown in the hover card,
// so nothing here re-renders per frame. Ambient life is CSS transforms only and still under reduced motion.

const ROLE_KEYS: Record<WorldAgent["role"], StringKey> = {
  builder: "worldRoleBuilder", reviewer: "worldRoleReviewer", content: "worldRoleContent", researcher: "worldRoleResearcher", ops: "worldRoleOps",
};
const STATE_KEYS: Record<WorldAgent["status"], StringKey> = {
  working: "worldStateWorking", approval: "worldStateApproval", failed: "worldStateFailed", done: "worldStateDone", idle: "worldStateIdle",
};
const TALLY: { status: WorldAgent["status"]; key: StringKey }[] = [
  { status: "working", key: "worldStateWorking" }, { status: "approval", key: "worldStateApproval" },
  { status: "failed", key: "worldStateFailed" }, { status: "done", key: "worldStateDone" },
];

const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const distance = (a: { x: number; y: number }, b: { x: number; y: number }) => Math.hypot(a.x - b.x, a.y - b.y);

/** How long an agent has been at it: "Just started", "12 min in", "1 h 5 min in". */
function elapsed(agent: WorldAgent, now: number, t: (key: StringKey) => string) {
  const from = Date.parse(agent.startedAt ?? agent.updatedAt ?? "");
  if (Number.isNaN(from)) return null;
  const minutes = Math.max(0, Math.floor((now - from) / 60_000));
  if (minutes < 1) return t("worldJustNow");
  if (minutes < 60) return t("worldMinutes").replace("{count}", String(minutes));
  return t("worldHours").replace("{hours}", String(Math.floor(minutes / 60))).replace("{minutes}", String(minutes % 60));
}

/** Paused while the page is hidden or the floor is scrolled away. */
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

/** The floor's width in px (960 where nothing can be measured). */
function useWidth(target: RefObject<HTMLElement | null>) {
  const [width, setWidth] = useState(960);
  useLayoutEffect(() => {
    const node = target.current;
    if (!node) return;
    const read = () => { const next = Math.round(node.clientWidth); if (next > 0) setWidth((was) => Math.abs(was - next) < 4 ? was : next); };
    read();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(read);
    observer.observe(node);
    return () => observer.disconnect();
  }, [target]);
  return width;
}

type Hop = { ms: number; hops: number };

/**
 * Who hops, and when. An agent that changes spot (its desk to "needs you" and back) or arrives after the
 * floor opened hops there; my Arca hops to the desk of anyone who starts working, then back. Nothing
 * hops under reduced motion, and agents already on the floor when it opens do not.
 */
function useHops(agents: readonly WorldAgent[], office: Office) {
  const before = useRef<Map<string, { spot: string; status: WorldAgent["status"]; x: number; y: number }> | null>(null);
  const timers = useRef(new Set<number>());
  const [hopping, setHopping] = useState<Record<string, Hop>>({});
  const [captain, setCaptain] = useState<{ x: number; y: number; hop: Hop } | null>(null);
  const [captainHop, setCaptainHop] = useState<Hop | null>(null);
  const fresh = before.current && before.current.size > 0 ? agents.filter((a) => !before.current!.has(a.id)).map((a) => a.id) : [];
  const later = (ms: number, run: () => void) => { const id = window.setTimeout(() => { timers.current.delete(id); run(); }, ms); timers.current.add(id); };
  useEffect(() => () => timers.current.forEach((id) => window.clearTimeout(id)), []);
  useLayoutEffect(() => {
    const was = before.current;
    before.current = new Map(agents.map((a) => [a.id, { spot: spotOf(a.status), status: a.status, x: office.seats[a.id]?.x ?? 0, y: office.seats[a.id]?.y ?? 0 }]));
    // The first agents to appear (the floor opening) are already there; they do not hop in.
    if (!was || was.size === 0 || still()) return;
    const moved: Record<string, Hop> = {};
    let dispatch: Seat | undefined;
    for (const agent of agents) {
      const seat = office.seats[agent.id], old = was.get(agent.id);
      if (!seat) continue;
      if (!old) moved[agent.id] = hopFor(distance(office.captain, seat));
      else if (old.spot !== spotOf(agent.status)) moved[agent.id] = hopFor(distance(seat, old));
      if (agent.status === "working" && old?.status !== "working") dispatch ??= seat;
    }
    for (const [id, hop] of Object.entries(moved)) {
      setHopping((now) => ({ ...now, [id]: hop }));
      later(hop.ms + 150, () => setHopping((now) => Object.fromEntries(Object.entries(now).filter(([key]) => key !== id))));
    }
    if (dispatch) {
      const to = { x: Math.max(8, dispatch.x - office.cell * 0.6), y: dispatch.y + 6 };
      const out = hopFor(distance(office.captain, to));
      setCaptain({ ...to, hop: out });
      setCaptainHop(out);
      later(out.ms + 1100, () => { setCaptain(null); setCaptainHop(out); later(out.ms + 150, () => setCaptainHop(null)); });
      later(out.ms + 150, () => setCaptainHop(null));
    }
  }, [agents, office]);
  return { hopping, fresh: new Set(fresh), captain, captainHop };
}

function Agent({ agent, seat, from, hop, entering, open, tip, onTip, clash }: {
  agent: WorldAgent; seat: Seat; from: { x: number; y: number }; hop?: Hop; entering: boolean;
  open?: (id: string) => void; tip: boolean; onTip: (id: string | null) => void;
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
  const at = arrived ? seat : from;
  const label = `${agent.title}, ${t(ROLE_KEYS[agent.role])}, ${t(STATE_KEYS[agent.status])}${agent.model ? `, ${modelShort(agent.model)}` : ""}${clash ? `, ${t("worldOverlapWith").replace("{title}", clash)}` : ""}`;
  const time = tip ? elapsed(agent, Date.now(), t) : null;
  const style = { "--x": at.x, "--y": at.y, ...(hop ? { "--hop-ms": `${hop.ms}ms`, "--hops": hop.hops } : {}) } as CSSProperties;
  const roam = seat.visit ? { "--dx": seat.visit.dx, "--dy": seat.visit.dy, "--dur": `${seat.visit.dur}s`, "--delay": `${seat.visit.delay}s` } as CSSProperties : undefined;
  return <button type="button" className="agent" data-sub={agent.parentId ? "" : undefined} data-hopping={hop ? "" : undefined} style={style} aria-label={label}
    onClick={() => open?.(agent.id)} onPointerEnter={() => onTip(agent.id)} onPointerLeave={() => onTip(null)} onFocus={() => onTip(agent.id)} onBlur={() => onTip(null)}>
    <span className="agent-roam" data-visit={seat.visit ? "" : undefined} style={roam}><MiniArca agent={agent} /></span>
    {agent.status === "approval" || agent.status === "failed" ? <span className="beacon" data-kind={agent.status} /> : null}
    {tip && <span className="agent-tip" role="tooltip">
      <strong>{agent.title || t("worldUntitled")}</strong>
      <span>{[t(ROLE_KEYS[agent.role]), modelShort(agent.model) || t("worldUnknownModel"), time].filter(Boolean).join(t("actionsUi.separator"))}</span>
      {agent.lastLine && <em>{agent.lastLine}</em>}
      {clash && <span className="agent-clash">{t("worldOverlapWith").replace("{title}", clash)}</span>}
    </span>}
  </button>;
}

function ZoneView({ zone }: { zone: Zone }) {
  const { t } = useLanguage();
  const lot = zone.lot;
  const title = zone.kind === "project" ? lot!.title ?? t("worldNoProject")
    : zone.kind === "captain" ? t("worldMyArca") : zone.kind === "needs" ? t("worldStateApproval") : t("worldLounge");
  return <section className="zone" data-kind={zone.kind} data-waiting={lot && lot.waiting > 0 || undefined} aria-label={title}
    style={{ left: zone.x, top: zone.y, width: zone.w, height: zone.h }}>
    <header className="zone-sign">
      <span className="zone-name">{title}</span>
      {lot && lot.working > 0 && <span className="lot-count" data-kind="working">{lot.working}</span>}
      {lot && lot.waiting > 0 && <span className="lot-count" data-kind="approval">{lot.waiting}</span>}
    </header>
    {lot && lot.hidden > 0 && <p className="lot-more">{t("worldMoreAgents").replace("{count}", String(lot.hidden))}</p>}
  </section>;
}

/** The floor: a header with the tally and the approvals waiting, then the office itself. */
export function WorldFloor({ departments, onOpen, sample, overlaps, label, onPaused }: {
  departments: readonly WorldDepartment[]; onOpen?: (id: string) => void; sample?: boolean;
  /** Pairs of threads that collide (`GET /v3/chat/map`); drawn as a dashed line between the two agents. */
  overlaps?: readonly ThreadOverlap[];
  /** The floor's accessible name. */
  label?: string;
  /** Reports when the floor is hidden or scrolled away, so the caller can stop reading. */
  onPaused?: (paused: boolean) => void;
}) {
  const { t } = useLanguage();
  const root = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const paused = usePaused(root);
  useEffect(() => onPaused?.(paused), [paused, onPaused]);
  const width = useWidth(stage);
  // Departments keep the place they first took, so a busy one does not make the others shuffle.
  const order = useRef<string[]>([]);
  const floor = useMemo(() => lots(departments), [departments]);
  const placed = useMemo((): Lot[] => {
    for (const lot of floor.lots) if (!order.current.includes(lot.id)) order.current.push(lot.id);
    return [...floor.lots].sort((a, b) => order.current.indexOf(a.id) - order.current.indexOf(b.id));
  }, [floor]);
  const office = useMemo(() => officeLayout(placed, width), [placed, width]);
  const everyone = useMemo(() => placed.flatMap((lot) => lot.agents), [placed]);
  const { hopping, fresh, captain, captainHop } = useHops(everyone, office);
  const [tip, setTip] = useState<string | null>(null);
  const count = (status: WorldAgent["status"]) => everyone.filter((a) => a.status === status).length;
  const waiting = everyone.filter((a) => a.status === "approval");
  // Two agents that collide (one folder, or the same file) get a dashed line between them.
  const byId = new Map(everyone.map((a) => [a.id, a]));
  const pairs = (overlaps ?? []).filter(({ threads: [a, b] }) => office.seats[a] && office.seats[b]);
  const clashOf = new Map(pairs.flatMap(({ threads: [a, b] }) => [[a, byId.get(b)!.title], [b, byId.get(a)!.title]] as const));
  const open = sample ? undefined : onOpen;
  const spot = captain ?? office.captain;
  const cap = { "--x": spot.x, "--y": spot.y, ...(captainHop ? { "--hop-ms": `${captainHop.ms}ms`, "--hops": captainHop.hops } : {}) } as CSSProperties;
  const stageStyle = { height: office.height, "--cell": `${office.cell}px`, "--row": `${office.row}px`, "--body": `${office.body}px` } as CSSProperties;
  return <div ref={root} className="world-floor" data-sample={sample ? "" : undefined} data-paused={paused || undefined}>
    <WorldTints />
    {!sample && <div className="floor-head">
      <div className="floor-tally" role="group" aria-label={t("worldFloor")}>
        {TALLY.map(({ status, key }) => count(status) > 0 && <span key={status} className="floor-chip" data-kind={status}><i />{t(key)} <b>{count(status)}</b></span>)}
        {everyone.length > 0 && TALLY.every(({ status }) => count(status) === 0) && <span className="floor-chip" data-kind="idle"><i />{t("worldStateIdle")} <b>{everyone.length}</b></span>}
      </div>
    </div>}
    {waiting.length > 0 && !sample && <div className="floor-banner" role="status">
      {waiting.slice(0, 3).map((agent) => <button key={agent.id} type="button" onClick={() => onOpen?.(agent.id)}><i />{t("worldNeedsYou")}<strong>{agent.title}</strong></button>)}
    </div>}
    <div ref={stage} className="office" role={label ? "group" : undefined} aria-label={label} data-narrow={office.narrow || undefined} style={stageStyle}>
      {office.zones.map((zone) => <ZoneView key={zone.id} zone={zone} />)}
      {office.desks.map((desk, i) => <span key={i} className="desk" data-on={desk.on || undefined}
        style={{ "--x": desk.x + 4, "--y": desk.y + (office.narrow ? 46 : 58) } as CSSProperties} />)}
      <span className="captain" data-hopping={captainHop ? "" : undefined} style={cap}><span className="captain-body"><ArcaPet size="card" mood={waiting.length ? "listening" : "idle"} /></span></span>
      {everyone.map((agent) => <Agent key={agent.id} agent={agent} seat={office.seats[agent.id]!} from={office.captain} hop={hopping[agent.id]}
        entering={fresh.has(agent.id)} open={open} tip={tip === agent.id} onTip={setTip} clash={clashOf.get(agent.id)} />)}
      {pairs.length > 0 && <svg className="overlap-lines" viewBox={`0 0 ${office.width} ${office.height}`} preserveAspectRatio="none" aria-hidden="true" focusable="false">
        {pairs.map(({ threads: [a, b] }) => {
          const from = office.seats[a]!, to = office.seats[b]!;
          return <line key={a + b} data-overlap={`${a}:${b}`} x1={from.x + office.cell / 2} y1={from.y + office.body / 2} x2={to.x + office.cell / 2} y2={to.y + office.body / 2} />;
        })}
      </svg>}
    </div>
    {floor.hiddenLots > 0 && <p className="lot-more">{t("worldMoreLots").replace("{count}", String(floor.hiddenLots))}</p>}
  </div>;
}
