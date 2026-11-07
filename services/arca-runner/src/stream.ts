export type Step = { kind: "init"; model: string } | { kind: "tool"; name: string; summary: string } | { kind: "text"; text: string } | { kind: "result"; ok: boolean; text: string; costUsd?: number };

const SUMMARY_KEYS = ["file_path", "command", "pattern", "url", "description", "prompt"];

export function parseStreamLine(line: string): Step | null {
  let j: any;
  try { j = JSON.parse(line); } catch { return null; }
  if (j.type === "system" && j.subtype === "init") return { kind: "init", model: String(j.model ?? "") };
  if (j.type === "result") return { kind: "result", ok: !j.is_error, text: String(j.result ?? ""), costUsd: typeof j.total_cost_usd === "number" ? j.total_cost_usd : undefined };
  if (j.type === "assistant") {
    const c = j.message?.content?.[0];
    if (c?.type === "text" && c.text?.trim()) return { kind: "text", text: c.text.slice(0, 500) };
    if (c?.type === "tool_use") {
      const key = SUMMARY_KEYS.find((k) => typeof c.input?.[k] === "string");
      return { kind: "tool", name: String(c.name), summary: key ? String(c.input[key]).slice(0, 200) : "" };
    }
  }
  return null;
}
