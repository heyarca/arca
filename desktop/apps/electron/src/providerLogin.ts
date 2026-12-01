// In-app sign-in for the two subscription CLIs (ChatGPT via Codex, Claude). The main process spawns
// the vendor CLI's own login, reads only the URL and one-time code it prints, and reports a small
// state machine to the renderer. It never reads, stores or prints a token: success is the CLI's
// exit code plus its own `status` command, and a pasted Claude code goes straight to the CLI's stdin.

import { execFile, spawn } from "node:child_process";
import { accessSync, constants } from "node:fs";
import { homedir } from "node:os";
import { delimiter, join } from "node:path";
import type { LoginPhase, ProviderLoginState } from "../../desktop/src/data/contract";

export type { LoginPhase, ProviderLoginState };

export const ACTIVE_PHASES: readonly LoginPhase[] = ["starting", "waiting", "verifying"];

// eslint-disable-next-line no-control-regex -- terminal escape sequences are the point
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b\][^\u0007]*\u0007/g;
export const stripAnsi = (text: string): string => text.replace(ANSI, "");

/** Codex `login --device-auth`: a verification URL and a code like `ABCD-EFGHI`. */
export function parseCodexDeviceAuth(output: string): { url?: string; code?: string } {
  const text = stripAnsi(output);
  const url = /https:\/\/auth\.openai\.com\/[^\s]*/.exec(text)?.[0];
  const afterStep = text.split(/one-time code/i)[1];
  const code = afterStep ? /\b([A-Z0-9]{3,6}-[A-Z0-9]{3,8})\b/.exec(afterStep)?.[1] : undefined;
  return { ...(url ? { url } : {}), ...(code ? { code } : {}) };
}

/** Claude `auth login`: "If the browser didn't open, visit: <url>". */
export function parseClaudeLogin(output: string): { url?: string } {
  const url = /https:\/\/(?:claude\.com|claude\.ai|console\.anthropic\.com|platform\.claude\.com)\/[^\s]*/.exec(stripAnsi(output))?.[0];
  return url ? { url } : {};
}

/** The last few lines of CLI output, safe to show: no escape codes, long token-like runs masked. */
export function safeDetail(output: string): string {
  const lines = stripAnsi(output).split(/\r?\n/).map(l => l.trim()).filter(Boolean).slice(-4);
  return lines.join("\n").replace(/https?:\/\/\S+/g, "<link>").replace(/[A-Za-z0-9_\-.]{28,}/g, "…").slice(-400);
}

type Spec = {
  command: string;
  args: string[];
  parse(output: string): { url?: string; code?: string };
  acceptsCode: boolean;
  /** Open the URL ourselves (the CLI does not). */
  openUrl: boolean;
  timeoutMs: number;
  /** The CLI's own question "am I signed in?"; true/false, never the credential. */
  status: { args: string[]; ok(exitCode: number, output: string): boolean };
};

export const LOGIN_SPECS: Record<string, Spec> = {
  codex: {
    command: "codex", args: ["login", "--device-auth"], parse: parseCodexDeviceAuth, acceptsCode: false, openUrl: true,
    timeoutMs: 15 * 60 * 1000, status: { args: ["login", "status"], ok: code => code === 0 },
  },
  claudeAgent: {
    command: "claude", args: ["auth", "login", "--claudeai"], parse: parseClaudeLogin, acceptsCode: true, openUrl: false,
    timeoutMs: 10 * 60 * 1000,
    status: { args: ["auth", "status", "--json"], ok: (code, out) => { try { return code === 0 && (JSON.parse(out) as { loggedIn?: unknown }).loggedIn === true; } catch { return false; } } },
  },
};

export const supportsInAppLogin = (driver: string): boolean => Object.hasOwn(LOGIN_SPECS, driver);

// The packaged app has launchd's short PATH; the CLIs live where Homebrew, npm and the vendors put them.
export function searchDirs(env: NodeJS.ProcessEnv, home = homedir()): string[] {
  const extra = ["/opt/homebrew/bin", "/usr/local/bin", join(home, ".local/bin"), join(home, ".claude/local"), join(home, ".npm-global/bin"), join(home, ".bun/bin"), join(home, ".volta/bin")];
  return [...new Set([...(env.PATH ?? "").split(delimiter).filter(Boolean), ...extra])];
}
export function findBinary(name: string, env: NodeJS.ProcessEnv, executable: (path: string) => boolean = isExecutable, home?: string): string | null {
  for (const dir of searchDirs(env, home)) { const path = join(dir, name); if (executable(path)) return path; }
  return null;
}
function isExecutable(path: string): boolean { try { accessSync(path, constants.X_OK); return true; } catch { return false; } }

export type ChildLike = {
  stdout: { on(event: "data", listener: (chunk: Buffer | string) => void): unknown } | null;
  stderr: { on(event: "data", listener: (chunk: Buffer | string) => void): unknown } | null;
  stdin: { write(data: string): unknown; end(): unknown } | null;
  kill(signal?: NodeJS.Signals): boolean;
  on(event: "exit", listener: (code: number | null, signal: NodeJS.Signals | null) => void): unknown;
  on(event: "error", listener: (error: NodeJS.ErrnoException) => void): unknown;
};
export type LoginDeps = {
  resolve(command: string): string | null;
  spawn(file: string, args: string[], env: NodeJS.ProcessEnv): ChildLike;
  /** Runs a short status command and resolves with its exit code and stdout. */
  run(file: string, args: string[], env: NodeJS.ProcessEnv): Promise<{ code: number; stdout: string }>;
  openUrl(url: string): Promise<void>;
  env: NodeJS.ProcessEnv;
  now?(): number;
  /** Terminal states are forgotten after this long (default 30s). */
  keepMs?: number;
};

export type LoginController = {
  start(driver: string): ProviderLoginState;
  state(): ProviderLoginState | null;
  cancel(): void;
  submitCode(code: string): boolean;
};

export function createLoginController(deps: LoginDeps): LoginController {
  const now = deps.now ?? Date.now;
  const keepMs = deps.keepMs ?? 30_000;
  let seq = 0;
  let current: ProviderLoginState | null = null;
  let child: ChildLike | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let endedAt = 0;
  let stdin: ChildLike["stdin"] = null;

  const set = (patch: Partial<ProviderLoginState>, id: number): void => {
    if (!current || current.id !== id) return;
    current = { ...current, ...patch };
    if (!ACTIVE_PHASES.includes(current.phase)) { endedAt = now(); clearTimeout(timer); child = null; stdin = null; }
  };
  const reap = (): void => { const c = child; child = null; if (c) { try { c.kill("SIGTERM"); } catch { /* already gone */ } } };

  function start(driver: string): ProviderLoginState {
    const id = ++seq;
    const spec = LOGIN_SPECS[driver];
    if (current && ACTIVE_PHASES.includes(current.phase)) { const old = current.id; reap(); set({ phase: "cancelled" }, old); }
    clearTimeout(timer);
    if (!spec) { current = { id, driver, phase: "failed", reason: "unsupported" }; endedAt = now(); return current; }
    const env = { ...deps.env, PATH: searchDirs(deps.env).join(delimiter), NO_COLOR: "1", TERM: "dumb" };
    const file = deps.resolve(spec.command);
    if (!file) { current = { id, driver, phase: "failed", reason: "notInstalled" }; endedAt = now(); return current; }
    current = { id, driver, phase: "starting", acceptsCode: spec.acceptsCode, expiresAt: now() + spec.timeoutMs };
    let output = "";
    let opened = false;
    let proc: ChildLike;
    try { proc = deps.spawn(file, spec.args, env); } catch { current = { ...current, phase: "failed", reason: "notInstalled" }; endedAt = now(); return current; }
    child = proc; stdin = proc.stdin;
    timer = setTimeout(() => { reap(); set({ phase: "timedOut" }, id); }, spec.timeoutMs);
    const feed = (chunk: Buffer | string): void => {
      output = (output + chunk.toString()).slice(-8000);
      const seen = spec.parse(output);
      if (!current || current.id !== id || !ACTIVE_PHASES.includes(current.phase)) return;
      if (seen.url || seen.code) {
        set({ phase: "waiting", ...(seen.url ? { url: seen.url } : {}), ...(seen.code ? { code: seen.code } : {}) }, id);
        if (spec.openUrl && seen.url && !opened) { opened = true; void deps.openUrl(seen.url).catch(() => undefined); }
      }
    };
    proc.stdout?.on("data", feed);
    proc.stderr?.on("data", feed);
    proc.on("error", error => { set({ phase: "failed", reason: error.code === "ENOENT" ? "notInstalled" : "exited", detail: safeDetail(error.message) }, id); });
    proc.on("exit", (code, signal) => {
      if (!current || current.id !== id || !ACTIVE_PHASES.includes(current.phase)) return;
      if (code !== 0) { set({ phase: "failed", reason: "exited", detail: safeDetail(output) || (signal ?? undefined) }, id); return; }
      set({ phase: "verifying" }, id);
      void deps.run(file, spec.status.args, env).then(
        result => set(spec.status.ok(result.code, result.stdout) ? { phase: "succeeded" } : { phase: "failed", reason: "notSignedIn" }, id),
        () => set({ phase: "failed", reason: "notSignedIn" }, id));
    });
    return current;
  }

  return {
    start,
    state() {
      if (current && !ACTIVE_PHASES.includes(current.phase) && now() - endedAt > keepMs) current = null;
      return current;
    },
    cancel() {
      if (!current) return;
      if (ACTIVE_PHASES.includes(current.phase)) { const id = current.id; reap(); set({ phase: "cancelled" }, id); } else current = null;
    },
    submitCode(code) {
      const text = code.trim();
      // A pasted code is one short token: refuse anything else instead of forwarding it blindly.
      if (!stdin || !current || current.phase !== "waiting" || !/^[\w\-#./+=]{6,512}$/.test(text)) return false;
      stdin.write(text + "\n");
      return true;
    },
  };
}

/** The real thing: spawn the CLI, open the system browser for Codex. */
export function createSystemLogin(openUrl: (url: string) => Promise<void>, resources?: string): LoginController {
  return createLoginController({
    env: process.env, openUrl,
    resolve: command => {
      const installed = findBinary(command, process.env);
      if (installed || command !== "codex" || !resources) return installed;
      const bundled = join(resources, "codex", "bin", command);
      return isExecutable(bundled) ? bundled : null;
    },
    spawn: (file, args, env) => spawn(file, args, { env, stdio: ["pipe", "pipe", "pipe"] }) as unknown as ChildLike,
    run: (file, args, env) => new Promise(resolve => {
      execFile(file, args, { env, timeout: 15_000 }, (error, stdout) => resolve({ code: error ? (typeof error.code === "number" ? error.code : 1) : 0, stdout: String(stdout) }));
    }),
  });
}
