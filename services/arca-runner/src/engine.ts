import { spawn as nodeSpawn, execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { dirname, join } from "node:path";
import { parseStreamLine, type Step } from "./stream.ts";

export type WorkerTask = { id: string; repo: string; prompt: string; model: "sonnet" | "opus" };
export interface WorkerEngine { start(t: WorkerTask, onStep: (s: Step) => void): Promise<{ ok: boolean; worktree: string; branch: string; text: string }> }

export class DirectEngine implements WorkerEngine {
  private spawn: typeof nodeSpawn;
  constructor(spawn: typeof nodeSpawn = nodeSpawn) { this.spawn = spawn; }
  async start(t: WorkerTask, onStep: (s: Step) => void) {
    const worktree = join(dirname(t.repo), ".arca-max-wt", t.id);
    const branch = `max/${t.id}`;
    execFileSync("git", ["-C", t.repo, "worktree", "add", "-q", worktree, "-b", branch]);
    const args = ["-p", t.prompt, "--model", t.model, "--output-format", "stream-json", "--verbose", "--permission-mode", "bypassPermissions"];
    const p = this.spawn("claude", args, { cwd: worktree, stdio: ["ignore", "pipe", "pipe"] });
    let result: Step | null = null;
    createInterface({ input: p.stdout! }).on("line", (line) => { const s = parseStreamLine(line); if (s) { if (s.kind === "result") result = s; onStep(s); } });
    let err = ""; p.stderr!.on("data", (b) => (err += b));
    const code: number = await new Promise((r) => p.on("close", r));
    const r = result as Extract<Step, { kind: "result" }> | null;
    return { ok: code === 0 && !!r?.ok, worktree, branch, text: r?.text ?? err.slice(-500) };
  }
}
