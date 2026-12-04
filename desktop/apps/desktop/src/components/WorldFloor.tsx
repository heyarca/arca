import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import type { ThreadOverlap, WorldAgent, WorldDepartment } from "../data/contract";
import { cellOf, columnsFor, lots, modelShort, placeAgents, yardRows } from "../data/worldAgents";
import type { Lot, Place } from "../data/worldAgents";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { ArcaPet } from "./ArcaPet";
import { MiniArca, WorldTints } from "./MiniArca";
import { random } from "./WorldScene";
import "../styles/world-floor.css";

// World's floor: one lot per project, each with a building, its desks and a bench. Agents are little
// Arcas that stand where their status puts them and walk (one transform) when it changes. The floor
// holds only {department, agent, position, state}; what an agent said last comes from the daemon's
// row and is shown in the hover card, so nothing here re-renders per frame.

const ROLE_KEYS: Record<WorldAgent["role"], StringKey> = {
  builder: "worldRoleBuilder", reviewer: "worldRoleReviewer", content: "worldRoleContent", researcher: "worldRoleResearcher", ops: "worldRoleOps",
};
const STATE_KEYS: Record<WorldAgent["status"], StringKey> = {
  working: "worldStateWorking", approval: "worldStateApproval", failed: "worldStateFailed", done: "worldStateDone", idle: "worldStateIdle",
};

/** How long an agent has been at it: "Just started", "12 min in", "1 h 5 min in". */
function elapsed(agent: WorldAgent, now: number, t: (key: StringKey) => string) {
  const from = Date.parse(agent.startedAt ?? agent.updatedAt ?? "");
  if (Number.isNaN(from)) return null;
  const minutes = Math.max(0, Math.floor((now - from) / 60_000));
  if (minutes < 1) return t("worldJustNow");
  if (minutes < 60) return t("worldMinutes").replace("{count}", String(minutes));
  return t("worldHours").replace("{hours}", String(Math.floor(minutes / 60))).replace("{minutes}", String(minutes % 60));
}

/** The building behind a lot: a broken tower from the lot's id, with a window lit per working agent. */
const Facade = memo(function Facade({ seed, lit }: { seed: string; lit: number }) {
  const shape = useMemo(() => {
    const next = random(seed);
    const w = 200, h = 74;
    const left = 14 + next() * 20, right = w - 14 - next() * 20;
    const topL = 8 + next() * 16, topR = 8 + next() * 30, notch = 0.3 + next() * 0.4;
    const points = [[left, h], [left, topL], [left + (right - left) * notch, topL - 3], [left + (right - left) * (notch + 0.12), topR + 6], [right, topR], [right, h]];
    const windows: { x: number; y: number }[] = [];
    for (let y = 26; y < h - 14; y += 14) for (let x = left + 12; x < right - 10; x += 16) if (next() > 0.2) windows.push({ x, y });
    return { points: points.map(([a, b]) => `${a!.toFixed(1)},${b!.toFixed(1)}`).join(" "), windows, door: left + 8 };
  }, [seed]);
  return <svg className="lot-facade" viewBox="0 0 200 74" preserveAspectRatio="xMidYMax meet" aria-hidden="true" focusable="false">
    <polygon points={shape.points} fill="var(--w-far)" />
    <g fill="var(--w-light)">{shape.windows.map((w, i) => <rect key={i} x={w.x} y={w.y} width="5" height="7" rx="1" opacity={i < lit ? 0.95 : 0.1} />)}</g>
    <rect x={shape.door} y="56" width="12" height="18" rx="5" fill="var(--w-mid)" />
  </svg>;
});

function useYard(agents: readonly WorldAgent[], columns: number) {
  const before = useRef<Record<string, Place>>({});
  const known = useRef<Set<string> | null>(null);
  const placed = useMemo(() => placeAgents(agents, before.current), [agents]);
  const [walking, setWalking] = useState<ReadonlySet<string>>(new Set());
  // Agents already on the floor when it opens do not walk in; later ones do, from the door.
  const fresh = known.current ? agents.filter((a) => !known.current!.has(a.id)).map((a) => a.id) : [];
  useLayoutEffect(() => {
    const moved = Object.keys(placed).filter((id) => before.current[id] && (before.current[id].zone !== placed[id]!.zone || before.current[id].index !== placed[id]!.index));
    before.current = placed;
    known.current = new Set([...(known.current ?? []), ...agents.map((a) => a.id)]);
    if (!moved.length && !fresh.length) return;
    setWalking(new Set([...moved, ...fresh]));
    const timer = window.setTimeout(() => setWalking(new Set()), 900);
    return () => window.clearTimeout(timer);
  }, [placed]);
  return { placed, walking, fresh: new Set(fresh), rows: yardRows(placed, columns) };
}

function Agent({ agent, place, deskRows, columns, walking, entering, open, tip, onTip, clash }: {
  agent: WorldAgent; place: Place; deskRows: number; columns: number; walking: boolean; entering: boolean;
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
  const cell = arrived ? cellOf(place, deskRows, columns) : { col: -1.4, row: 0 };
  const label = `${agent.title}, ${t(ROLE_KEYS[agent.role])}, ${t(STATE_KEYS[agent.status])}${agent.model ? `, ${modelShort(agent.model)}` : ""}${clash ? `, ${t("worldOverlapWith").replace("{title}", clash)}` : ""}`;
  const now = tip ? Date.now() : 0;
  const time = tip ? elapsed(agent, now, t) : null;
  return <button type="button" className="agent" data-sub={agent.parentId ? "" : undefined} data-walking={walking || !arrived || undefined}
    style={{ "--c": cell.col, "--r": cell.row } as CSSProperties} aria-label={label}
    onClick={() => open?.(agent.id)} onPointerEnter={() => onTip(agent.id)} onPointerLeave={() => onTip(null)} onFocus={() => onTip(agent.id)} onBlur={() => onTip(null)}>
    <MiniArca agent={agent} />
    {agent.status === "approval" || agent.status === "failed" ? <span className="beacon" data-kind={agent.status} /> : null}
    {tip && <span className="agent-tip" role="tooltip">
      <strong>{agent.title || t("worldUntitled")}</strong>
      <span>{[t(ROLE_KEYS[agent.role]), modelShort(agent.model) || t("worldUnknownModel"), time].filter(Boolean).join(t("actionsUi.separator"))}</span>
      {agent.lastLine && <em>{agent.lastLine}</em>}
      {clash && <span className="agent-clash">{t("worldOverlapWith").replace("{title}", clash)}</span>}
    </span>}
  </button>;
}

function LotView({ lot, open, overlaps = [] }: { lot: Lot; open?: (id: string) => void; overlaps?: readonly ThreadOverlap[] }) {
  const { t } = useLanguage();
  const columns = columnsFor(lot.agents.length);
  const { placed, walking, fresh, rows } = useYard(lot.agents, columns);
  const [tip, setTip] = useState<string | null>(null);
  const { deskRows, loungeRows, deskSlots } = rows;
  const busy = new Set(lot.agents.filter((a) => a.status === "working").map((a) => placed[a.id]!.index));
  const style = { "--cols": columns, "--rows": deskRows + loungeRows } as CSSProperties;
  // Two agents that collide (one folder, or the same file) get a dashed line between them.
  const here = new Map(lot.agents.map((a) => [a.id, a]));
  const pairs = overlaps.filter(({ threads: [a, b] }) => here.has(a) && here.has(b) && placed[a] && placed[b]);
  const clashOf = new Map(pairs.flatMap(({ threads: [a, b] }) => [[a, here.get(b)!.title], [b, here.get(a)!.title]] as const));
  return <section className="lot" aria-label={lot.title ?? t("projectScratch")} style={style} data-waiting={lot.waiting > 0 || undefined}>
    <header className="lot-sign">
      <span className="lot-name">{lot.title ?? t("projectScratch")}</span>
      {lot.working > 0 && <span className="lot-count" data-kind="working">{lot.working}</span>}
      {lot.waiting > 0 && <span className="lot-count" data-kind="approval">{lot.waiting}</span>}
    </header>
    <Facade seed={lot.id} lit={lot.working * 3} />
    <div className="yard">
      {Array.from({ length: deskSlots }, (_, i) => <span key={i} className="desk" data-on={busy.has(i) || undefined}
        style={{ "--c": i % columns, "--r": Math.floor(i / columns) } as CSSProperties} />)}
      {Array.from({ length: loungeRows }, (_, i) => <span key={`b${i}`} className="bench" style={{ "--r": deskRows + i } as CSSProperties} />)}
      {lot.agents.map((agent) => <Agent key={agent.id} agent={agent} place={placed[agent.id]!} deskRows={deskRows} columns={columns}
        walking={walking.has(agent.id)} entering={fresh.has(agent.id)} open={open} tip={tip === agent.id} onTip={setTip} clash={clashOf.get(agent.id)} />)}
      {pairs.length > 0 && <svg className="overlap-lines" viewBox={`0 0 ${columns} ${deskRows + loungeRows}`} preserveAspectRatio="none" aria-hidden="true" focusable="false">
        {pairs.map(({ threads: [a, b] }) => {
          const from = cellOf(placed[a]!, deskRows, columns), to = cellOf(placed[b]!, deskRows, columns);
          return <line key={a + b} data-overlap={`${a}:${b}`} x1={from.col + 0.5} y1={from.row + 0.3} x2={to.col + 0.5} y2={to.row + 0.3} />;
        })}
      </svg>}
    </div>
    {lot.hidden > 0 && <p className="lot-more">{t("worldMoreAgents").replace("{count}", String(lot.hidden))}</p>}
  </section>;
}

const TALLY: { status: WorldAgent["status"]; key: StringKey }[] = [
  { status: "working", key: "worldStateWorking" }, { status: "approval", key: "worldStateApproval" },
  { status: "failed", key: "worldStateFailed" }, { status: "done", key: "worldStateDone" },
];

/** The floor over the city: a header with the boss and the tally, the approvals waiting, then the lots. */
export function WorldFloor({ departments, onOpen, sample, overlaps }: { departments: readonly WorldDepartment[]; onOpen?: (id: string) => void; sample?: boolean;
  /** Pairs of threads that collide (`GET /v3/chat/map`); drawn as a dashed line between the two agents. */
  overlaps?: readonly ThreadOverlap[] }) {
  const { t } = useLanguage();
  const floor = useMemo(() => lots(departments), [departments]);
  const everyone = floor.lots.flatMap((lot) => lot.agents);
  const count = (status: WorldAgent["status"]) => floor.lots.reduce((sum, lot) => sum + lot.agents.filter((a) => a.status === status).length, 0);
  const waiting = everyone.filter((a) => a.status === "approval");
  return <div className="world-floor" data-sample={sample ? "" : undefined}>
    <WorldTints />
    <div className="floor-head">
      <ArcaPet size="card" mood={waiting.length ? "listening" : "idle"} />
      <div className="floor-tally" role="group" aria-label={t("worldFloor")}>
        {TALLY.map(({ status, key }) => count(status) > 0 && <span key={status} className="floor-chip" data-kind={status}><i />{t(key)} <b>{count(status)}</b></span>)}
        {everyone.length > 0 && TALLY.every(({ status }) => count(status) === 0) && <span className="floor-chip" data-kind="idle"><i />{t("worldStateIdle")} <b>{everyone.length}</b></span>}
      </div>
    </div>
    {waiting.length > 0 && !sample && <div className="floor-banner" role="status">
      {waiting.slice(0, 3).map((agent) => <button key={agent.id} type="button" onClick={() => onOpen?.(agent.id)}><i />{t("worldNeedsYou")}<strong>{agent.title}</strong></button>)}
    </div>}
    <div className="lots">{floor.lots.map((lot) => <LotView key={lot.id} lot={lot} open={sample ? undefined : onOpen} overlaps={overlaps} />)}</div>
    {floor.hiddenLots > 0 && <p className="lot-more">{t("worldMoreLots").replace("{count}", String(floor.hiddenLots))}</p>}
  </div>;
}
