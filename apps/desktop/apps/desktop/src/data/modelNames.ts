import type { ProviderMark } from "../assets/providerMarks";
import { markFor } from "../components/ModelPicker";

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

/** The provider mark for a thread's model; the engine's provider id first, then the model name. */
export function agentMark(agent: { provider: string | null; model: string | null }): ProviderMark | null {
  const model = (agent.model ?? "").toLowerCase();
  const byModel = /(^|[/-])(sol|astra|luna|terra)(-|$)/.test(model) ? "openai" : model;
  return markFor(agent.provider ?? "") ?? markFor(byModel);
}
