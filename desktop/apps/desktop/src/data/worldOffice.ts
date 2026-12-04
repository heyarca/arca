import type { WorldAgent } from "./contract";
import type { Lot } from "./worldAgents";

// World's office, seen from above: one floor plan in floor units (CSS px on the floor before the camera
// tilts it). Every project is a room with a desk per agent; the front of the office is a commons with my
// Arca's desk by the door and a small lounge where resting agents sit. Pure: agents and lots in, rooms,
// desks, props and spots out, so the screen only places things and tests can read the plan directly.
// Floor axes: x runs to the right corner of the diamond, y to the left one; the viewer looks from +x +y.

/** Camera tilt (degrees from straight down) and the turn of the floor; the view math below uses both. */
export const TILT = 56;
export const TURN = 45;

export const DESK = { w: 46, d: 26, h: 15 } as const;
/** How tall an Arca stands, in floor units. */
export const FIGURE = 40;
const PITCH_X = 74, PITCH_Y = 76, PAD = 22, SEAT = 22, LABEL = 26, CORRIDOR = 36, MARGIN = 34, COMMONS = 132, SLOT = 34;

export type Room = { id: string; title: string | null; hidden: number; x: number; y: number; w: number; d: number; waiting: boolean };
export type Desk = { id: string; x: number; y: number; on: boolean };
export type Spot = { x: number; y: number; at: "desk" | "lounge" | "captain"; room: string | null };
export type Prop = { kind: "plant" | "sofa" | "table" | "mat"; x: number; y: number; w: number; d: number };
export type Office = {
  width: number; depth: number; rooms: Room[]; desks: Desk[]; props: Prop[];
  lounge: { x: number; y: number; w: number; d: number };
  captain: Spot; captainDesk: Desk; spots: Record<string, Spot>;
};

/** Desks per row in a room: two for a pair, three up to six, four beyond. */
const columnsFor = (n: number) => (n <= 2 ? Math.max(1, n) : n <= 6 ? 3 : 4);

export function officePlan(lots: readonly Lot[]): Office {
  const most = Math.max(2, ...lots.map((lot) => lot.agents.length));
  const cols = columnsFor(most), rows = Math.ceil(most / cols);
  // Every room is the same size, so the floor reads as one tidy grid; a quieter room just has more air.
  const roomW = 2 * PAD + (cols - 1) * PITCH_X + DESK.w;
  const roomD = PAD + SEAT + (rows - 1) * PITCH_Y + DESK.d + LABEL;
  const grid = lots.length <= 1 ? 1 : lots.length <= 4 ? 2 : 3;
  const gridRows = Math.ceil(lots.length / grid);
  const idle = lots.flatMap((lot) => lot.agents).filter((a) => a.status === "idle");
  const loungeCols = Math.min(6, Math.max(4, idle.length));
  const lounge = { w: Math.max(176, 40 + loungeCols * SLOT), d: 0, x: 0, y: 0 };
  const loungeRows = Math.max(1, Math.ceil(idle.length / loungeCols));
  lounge.d = 74 + loungeRows * 26;
  const roomsW = lots.length ? grid * roomW + (grid - 1) * CORRIDOR : 0;
  const width = 2 * MARGIN + Math.max(roomsW, 150 + CORRIDOR + lounge.w);
  const roomsD = lots.length ? gridRows * roomD + (gridRows - 1) * CORRIDOR + CORRIDOR : 0;
  const commons = Math.max(COMMONS, lounge.d + 28);
  const depth = 2 * MARGIN + roomsD + commons;

  const rooms: Room[] = [], desks: Desk[] = [], spots: Record<string, Spot> = {};
  // Center the room grid when the commons is the wider of the two.
  const left = MARGIN + (width - 2 * MARGIN - roomsW) / 2;
  lots.forEach((lot, i) => {
    const x = left + (i % grid) * (roomW + CORRIDOR), y = MARGIN + Math.floor(i / grid) * (roomD + CORRIDOR);
    rooms.push({ id: lot.id, title: lot.title, hidden: lot.hidden, x, y, w: roomW, d: roomD, waiting: lot.waiting > 0 });
    lot.agents.forEach((agent, j) => {
      const dx = x + PAD + (j % cols) * PITCH_X, dy = y + PAD + SEAT + Math.floor(j / cols) * PITCH_Y;
      desks.push({ id: agent.id, x: dx, y: dy, on: agent.status === "working" });
      // The agent stands behind its desk, so the desk sits between it and the viewer.
      spots[agent.id] = { x: dx + DESK.w * 0.64, y: dy - 4, at: "desk", room: lot.id };
    });
  });

  const front = MARGIN + roomsD;
  lounge.x = width - MARGIN - lounge.w;
  lounge.y = front + (commons - lounge.d) / 2;
  idle.forEach((agent, i) => {
    spots[agent.id] = { x: lounge.x + 34 + (i % loungeCols) * SLOT, y: lounge.y + 66 + Math.floor(i / loungeCols) * 26, at: "lounge", room: null };
  });
  const captainDesk: Desk = { id: "captain", x: MARGIN + 46, y: front + commons / 2 - 2, on: true };
  const captain: Spot = { x: captainDesk.x + DESK.w * 0.64, y: captainDesk.y - 4, at: "captain", room: null };
  const props: Prop[] = [
    { kind: "mat", x: MARGIN + 34, y: depth - 18, w: 70, d: 18 },
    { kind: "sofa", x: lounge.x + 20, y: lounge.y + 10, w: Math.min(120, lounge.w - 70), d: 22 },
    { kind: "table", x: lounge.x + lounge.w / 2 - 18, y: lounge.y + 38, w: 36, d: 20 },
    { kind: "plant", x: lounge.x + lounge.w - 26, y: lounge.y + 12, w: 16, d: 16 },
    { kind: "plant", x: MARGIN - 20, y: MARGIN - 20, w: 16, d: 16 },
    { kind: "plant", x: width - MARGIN + 4, y: MARGIN - 20, w: 16, d: 16 },
  ];
  return { width, depth, rooms, desks, props, lounge, captain, captainDesk, spots };
}

/** Which kind of spot an agent stands at for its status; a change of spot is what makes it hop. */
export const spotOf = (status: WorldAgent["status"]): "desk" | "lounge" => (status === "idle" ? "lounge" : "desk");

/** A hop across `distance` floor units: how long it takes and how many little hops it is made of. */
export function hopFor(distance: number) {
  return { ms: Math.round(Math.min(1700, Math.max(850, 650 + distance * 1.4))), hops: distance < 170 ? 3 : 4 };
}

// The camera: screen px from floor units, relative to the office's center, before zoom.
const rad = (deg: number) => (deg * Math.PI) / 180;
const C = Math.cos(rad(TURN)), S = Math.sin(rad(TURN)), CT = Math.cos(rad(TILT)), ST = Math.sin(rad(TILT));
export function project(office: Pick<Office, "width" | "depth">, x: number, y: number, z = 0) {
  const u = x - office.width / 2, v = y - office.depth / 2;
  return { x: (u - v) * C, y: (u + v) * S * CT - z * ST };
}

export type View = { x: number; y: number; zoom: number };
/** The view that fits the whole office in a viewport of `w` x `h` px, and the zoom limits around it. */
export function fitView(office: Pick<Office, "width" | "depth">, w: number, h: number): View & { min: number; max: number } {
  const span = (office.width + office.depth) * C;
  const tall = (office.width + office.depth) * S * CT + (FIGURE + 30) * ST;
  // A narrow window would shrink the whole office to a stamp: start closer there and let a drag reach the rest.
  const narrow = w < 640 ? 1.5 : 1;
  const zoom = Math.max(0.2, Math.min((w * 0.9 * narrow) / span, (h * 0.86) / tall, 1.6));
  return { x: 0, y: ((FIGURE + 30) * ST * zoom) / 2, zoom, min: zoom * 0.6, max: Math.max(zoom * 2.6, 2.4) };
}

/** Zoom by `factor` about a point (px from the viewport center), within the limits. */
export function zoomAt(view: View, factor: number, at: { x: number; y: number }, limits: { min: number; max: number }): View {
  const zoom = Math.min(limits.max, Math.max(limits.min, view.zoom * factor));
  const k = zoom / view.zoom;
  return { zoom, x: at.x - (at.x - view.x) * k, y: at.y - (at.y - view.y) * k };
}

/** Keeps the office's center within the viewport so it can never be dragged out of sight. */
export function clampView(view: View, w: number, h: number): View {
  return { ...view, x: Math.max(-w / 2, Math.min(w / 2, view.x)), y: Math.max(-h / 2, Math.min(h / 2, view.y)) };
}
