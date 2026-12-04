import type { WorldAgent } from "./contract";
import type { Lot } from "./worldAgents";

// World's office: one shared floor. Every project is a desk zone, plus three shared spots: my Arca's
// own, a "needs you" spot and a coffee corner. This turns the floor's agents and its width into pixel
// positions (zones, seats, desks) and nothing else, so the screen only has to place things.
// Working, finished and stuck agents sit at their project's desk, waiting ones stand at "needs you",
// resting ones stay at their desk and (some of them) wander to the coffee corner now and then.

export type ZoneKind = "captain" | "needs" | "lounge" | "project";
export type Zone = { id: string; kind: ZoneKind; lot?: Lot; x: number; y: number; w: number; h: number; cols: number; slots: number };
/** Where an agent stands: its zone kind, a pixel position, and the round trip to the coffee corner. */
export type Seat = { kind: "home" | "needs"; zone: string; x: number; y: number;
  visit: { dx: number; dy: number; dur: number; delay: number } | null };
export type Desk = { x: number; y: number; on: boolean };
export type Office = {
  width: number; height: number; cell: number; row: number; body: number; narrow: boolean;
  zones: Zone[]; captain: { x: number; y: number }; seats: Record<string, Seat>; desks: Desk[];
};

const PAD = 16, GAP = 14, HEAD = 30, FOOT = 12, INSET = 12;
/** A stable number from an id, to stagger the idle wandering without a random source. */
export function hash(id: string) {
  let sum = 0;
  for (const c of id) sum = (sum * 31 + c.charCodeAt(0)) >>> 0;
  return sum;
}

export function officeLayout(lots: readonly Lot[], width: number): Office {
  const narrow = width < 520;
  const cell = narrow ? 56 : 76, row = narrow ? 90 : 104, body = narrow ? 42 : 58;
  const maxCols = Math.max(1, Math.min(6, Math.floor((width - 2 * PAD - 2 * INSET) / cell)));
  const agents = lots.flatMap((lot) => lot.agents);
  const waiting = agents.filter((a) => a.status === "approval");
  const idle = agents.filter((a) => a.status === "idle");

  let x = PAD, y = PAD, line = 0;
  const zones: Zone[] = [];
  const zone = (id: string, kind: ZoneKind, count: number, lot?: Lot): Zone => {
    const slots = Math.max(kind === "project" ? 1 : 2, count), cols = Math.min(slots, maxCols), rows = Math.ceil(slots / cols);
    const w = cols * cell + 2 * INSET, h = HEAD + rows * row + FOOT;
    if (x > PAD && x + w > width - PAD) { x = PAD; y += line + GAP; line = 0; }
    const placed: Zone = { id, kind, lot, x, y, w, h, cols, slots };
    x += w + GAP; line = Math.max(line, h);
    zones.push(placed);
    return placed;
  };
  const slotAt = (z: Zone, i: number) => ({ x: z.x + INSET + (i % z.cols) * cell, y: z.y + HEAD + Math.floor(i / z.cols) * row });

  const captain = zone("captain", "captain", 1);
  const needs = agents.length > 0 ? zone("needs", "needs", waiting.length) : undefined;
  const lounge = agents.length > 0 ? zone("lounge", "lounge", idle.length) : undefined;
  const projects = lots.map((lot) => zone(lot.id, "project", lot.agents.length, lot));

  const seats: Record<string, Seat> = {};
  const desks: Desk[] = [];
  projects.forEach((z) => z.lot!.agents.forEach((agent, i) => {
    const at = slotAt(z, i);
    desks.push({ ...at, on: agent.status === "working" });
    seats[agent.id] = { kind: "home", zone: z.id, ...at, visit: null };
  }));
  waiting.forEach((agent, i) => { seats[agent.id] = { kind: "needs", zone: "needs", ...slotAt(needs!, i), visit: null }; });
  idle.forEach((agent, i) => {
    const h = hash(agent.id);
    if (h % 2) return;
    const home = seats[agent.id]!, there = slotAt(lounge!, i);
    seats[agent.id] = { ...home, visit: { dx: there.x - home.x, dy: there.y - home.y, dur: 26 + (h % 14), delay: -(h % 23) } };
  });
  return { width, height: y + line + PAD, cell, row, body, narrow, zones, captain: slotAt(captain, 0), seats, desks };
}

/** Which spot an agent stands at for its status; a change of spot is what makes it hop. */
export const spotOf = (status: WorldAgent["status"]): "home" | "needs" => status === "approval" ? "needs" : "home";

/** A hop across `distance` px: how long it takes and how many little hops it is made of. */
export function hopFor(distance: number) {
  return { ms: Math.round(Math.min(1700, Math.max(850, 650 + distance * 1.4))), hops: distance < 170 ? 3 : 4 };
}
