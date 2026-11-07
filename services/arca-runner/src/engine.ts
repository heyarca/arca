import { spawn as nodeSpawn, execFileSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { createInterface } from "node:readline";
import { dirname, join } from "node:path";
import { parseStreamLine, type Step } from "./stream.ts";

export type WorkerTask = { id: string; repo: string; prompt: string; model: "sonnet" | "opus" };
export type ChangedFile = { path: string; content?: string };
export type WorkerResult = { ok: boolean; worktree: string; branch: string; text: string; commit?: string; files?: ChangedFile[] };
export interface WorkerEngine { start(t: WorkerTask, onStep: (s: Step) => void): Promise<WorkerResult> }

const INLINE_MAX = 40_000; // relay payloads cap at 64 KB
const git = (cwd: string, ...args: string[]) => execFileSync("git", ["-C", cwd, ...args]).toString().trim();

/** Files committed since `base`, with small UTF-8 text inlined so Slack can show them. */
function changedFiles(worktree: string, base: string): ChangedFile[] {
  return git(worktree, "diff", "--name-only", base, "HEAD").split("\n").filter(Boolean).slice(0, 10).map((rel) => {
    const path = join(worktree, rel);
    try {
      if (statSync(path).size > INLINE_MAX) return { path };
      const buf = readFileSync(path);
      return buf.includes(0) ? { path } : { path, content: buf.toString("utf8") };
    } catch { return { path }; } // deleted in the commit
  });
}

export class DirectEngine implements WorkerEngine {
  private spawn: typeof nodeSpawn;
  constructor(spawn: typeof nodeSpawn = nodeSpawn) { this.spawn = spawn; }
  async start(t: WorkerTask, onStep: (s: Step) => void) {
    const worktree = join(dirname(t.repo), ".arca-max-wt", t.id);
    const branch = `max/${t.id}`;
    execFileSync("git", ["-C", t.repo, "worktree", "add", "-q", worktree, "-b", branch]);
    const base = git(worktree, "rev-parse", "HEAD");
    const args = ["-p", t.prompt, "--model", t.model, "--output-format", "stream-json", "--verbose", "--permission-mode", "bypassPermissions"];
    const p = this.spawn("claude", args, { cwd: worktree, stdio: ["ignore", "pipe", "pipe"] });
    let result: Step | null = null;
    createInterface({ input: p.stdout! }).on("line", (line) => { const s = parseStreamLine(line); if (s) { if (s.kind === "result") result = s; onStep(s); } });
    let err = ""; p.stderr!.on("data", (b) => (err += b));
    const code: number = await new Promise((r) => p.on("close", r));
    const r = result as Extract<Step, { kind: "result" }> | null;
    const head = git(worktree, "rev-parse", "HEAD");
    const committed = head !== base ? { commit: head.slice(0, 12), files: changedFiles(worktree, base) } : {};
    return { ok: code === 0 && !!r?.ok, worktree, branch, text: r?.text ?? err.slice(-500), ...committed };
  }
}
