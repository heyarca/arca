import type { ProviderMark } from "../assets/providerMarks";
import { markFor } from "../components/ModelPicker";
import type { WorldAgent, WorldDepartment } from "./contract";

// World's floor: what each little Arca wears (by role) and how a department's agents are laid out.
// The daemon decides role and status (`GET /v3/chat/world`); this only turns them into what is drawn.

export type AgentRole = WorldAgent["role"];
export const ROLES: readonly AgentRole[] = ["builder", "reviewer", "content", "researcher", "ops"];
/** Agents drawn per department; the rest are counted, not drawn. */
export const LOT_LIMIT = 12;
/** Departments drawn on the floor; quieter ones wait behind a count. */
export const FLOOR_LIMIT = 6;

/** The builders alternate between a pickaxe and a hammer, so a crew of them does not look cloned. */
export function tool(agent: Pick<WorldAgent, "id" | "role">): "pickaxe" | "hammer" | null {
  if (agent.role !== "builder") return null;
  let sum = 0;
  for (const c of agent.id) sum += c.charCodeAt(0);
  return sum % 2 === 0 ? "pickaxe" : "hammer";
}

/** "claude-opus-5-5" → "Opus 5.5", "openai-sub/gpt-6.2-sol" → "GPT-6.2 Sol", "gemini-3-pro" → "Gemini 3 Pro". */
export function modelShort(model: string | null | undefined): string {
  const name = (model ?? "").split("/").pop() ?? "";
  const parts = name.replace(/^claude-/, "").split("-").filter(Boolean);
  const out: string[] = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i]!;
    if (/^\d+$/.test(part) && /^\d+$/.test(parts[i + 1] ?? "")) { out.push(`${part}.${parts[++i]}`); continue; }
    out.push(part.toLowerCase() === "gpt" ? "GPT" : /^\d/.test(part) ? part : part[0]!.toUpperCase() + part.slice(1));
  }
  // "GPT 6.2 Sol" reads as "GPT-6.2 Sol": the version belongs to the name.
  return out.join(" ").replace(/^GPT (\d)/, "GPT-$1");
}

/** The word on an agent's pin: the model line without its version ("Opus", "Sol"), or the first word. */
export function modelPin(model: string | null | undefined): string {
  const words = modelShort(model).split(" ").filter((w) => !/^(GPT-)?[\d.]+$/.test(w));
  return words[0] ?? "";
}

/** The provider mark for a thread's model; the engine's provider id first, then the model name. */
export function agentMark(agent: Pick<WorldAgent, "provider" | "model">): ProviderMark | null {
  const model = (agent.model ?? "").toLowerCase();
  const byModel = /(^|[/-])(sol|astra|luna|terra)(-|$)/.test(model) ? "openai" : model;
  return markFor(agent.provider ?? "") ?? markFor(byModel);
}

export type Lot = { id: string; title: string | null; agents: WorldAgent[]; hidden: number; working: number; waiting: number };

/**
 * The floor: departments busiest first, each department's agents with a sub-agent right after the
 * parent that started it, at most `LOT_LIMIT` drawn. `title` is null for chats without a project.
 */
export function lots(departments: readonly WorldDepartment[]): { lots: Lot[]; hiddenLots: number } {
  const all = departments.filter((d) => d.agents.length > 0).map((d): Lot => {
    const ids = new Set(d.agents.map((a) => a.id));
    const kids = new Map<string, WorldAgent[]>();
    for (const agent of d.agents) {
      if (agent.parentId && ids.has(agent.parentId)) kids.set(agent.parentId, [...(kids.get(agent.parentId) ?? []), agent]);
    }
    const ordered: WorldAgent[] = [];
    for (const agent of d.agents) {
      if (agent.parentId && ids.has(agent.parentId)) continue;
      ordered.push(agent, ...(kids.get(agent.id) ?? []));
    }
    return {
      id: d.id, title: d.title, agents: ordered.slice(0, LOT_LIMIT), hidden: Math.max(0, ordered.length - LOT_LIMIT),
      working: d.agents.filter((a) => a.status === "working").length, waiting: d.agents.filter((a) => a.status === "approval").length,
    };
  });
  const busy = (lot: Lot) => (lot.waiting ? 0 : lot.working ? 1 : 2);
  const sorted = [...all].sort((a, b) => busy(a) - busy(b));
  return { lots: sorted.slice(0, FLOOR_LIMIT), hiddenLots: Math.max(0, sorted.length - FLOOR_LIMIT) };
}

/** Slots per row in a department's yard, at most. */
export const COLUMNS = 6;
export type Place = { zone: "desk" | "lounge"; index: number };

/** Slots per row for a department: as many as it has agents, between 3 and `COLUMNS`. */
export const columnsFor = (agents: number) => Math.min(COLUMNS, Math.max(3, agents));

/**
 * Who sits where. Working, waiting, failed and just-finished agents are at a desk; the rest rest on
 * the bench. An agent keeps its slot while it stays in its zone, so one finishing does not shuffle
 * the others; a new or moving agent takes the lowest free slot of its zone.
 */
export function placeAgents(agents: readonly WorldAgent[], previous: Record<string, Place> = {}): Record<string, Place> {
  const next: Record<string, Place> = {};
  const used = { desk: new Set<number>(), lounge: new Set<number>() };
  const zoneOf = (agent: WorldAgent): Place["zone"] => agent.status === "idle" ? "lounge" : "desk";
  for (const agent of agents) {
    const before = previous[agent.id];
    if (before && before.zone === zoneOf(agent) && !used[before.zone].has(before.index)) {
      next[agent.id] = before;
      used[before.zone].add(before.index);
    }
  }
  for (const agent of agents) {
    if (next[agent.id]) continue;
    const zone = zoneOf(agent);
    let index = 0;
    while (used[zone].has(index)) index++;
    used[zone].add(index);
    next[agent.id] = { zone, index };
  }
  return next;
}

/** Rows of desks and of bench a placement needs (a yard always has one desk row). */
export function yardRows(placed: Record<string, Place>, columns: number) {
  let desk = 0, lounge = 0;
  for (const { zone, index } of Object.values(placed)) {
    if (zone === "desk") desk = Math.max(desk, index + 1); else lounge = Math.max(lounge, index + 1);
  }
  const deskRows = Math.max(1, Math.ceil(desk / columns));
  return { deskRows, loungeRows: Math.ceil(lounge / columns), deskSlots: deskRows * columns };
}

/** Grid cell of a place; the bench sits under as many desk rows as the desks in use need. */
export function cellOf(place: Place, deskRows: number, columns: number) {
  const row = Math.floor(place.index / columns);
  return { col: place.index % columns, row: place.zone === "desk" ? row : deskRows + row };
}
