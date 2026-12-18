import type { ProviderMark } from "../assets/providerMarks";
import { markFor } from "../components/ModelPicker";
import type { StringKey } from "../strings/catalog";
import type { WorldAgent, WorldDepartment } from "./contract";

// World's floor: what each little Arca wears (by role) and how a department's agents are laid out.
// The daemon decides role and status (`GET /v3/chat/world`); this only turns them into what is drawn.

export type AgentRole = WorldAgent["role"];
export const ROLES: readonly AgentRole[] = ["builder", "reviewer", "content", "researcher", "ops"];
export const STATE_KEYS: Record<WorldAgent["status"], StringKey> = {
  working: "worldStateWorking", approval: "worldStateApproval", failed: "worldStateFailed", done: "worldStateDone", idle: "worldStateIdle",
};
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

/** "claude-opus-5-5" → "Claude Opus 5.5". Models Arca can't name (no known mark) come back as the raw id. */
export function modelDisplay(provider: string | null | undefined, model: string | null | undefined): string {
  const raw = model ?? "";
  if (!agentMark({ provider: provider ?? null, model: raw })) return raw;
  return /^claude-/i.test(raw.split("/").pop() ?? "") ? `Claude ${modelShort(raw)}` : modelShort(raw);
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
