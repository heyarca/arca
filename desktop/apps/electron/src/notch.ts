// Arca in the Mac notch: the shell launches the Swift helper (apps/notch) next to the bundled chat
// daemon and stops it with the app. The daemon port and bearer go down the helper's stdin, never
// argv, env or disk. The helper answers with one JSON line per click; each is validated here
// before the shell acts on it.

import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { createInterface } from "node:readline";

export type NotchMessage =
  | { type: "ready" }
  | { type: "toggle-window" }
  | { type: "open-thread"; id: string }
  | { type: "open-meeting"; id: string }
  | { type: "attach"; paths: string[] }
  | { type: "snapshot"; path: string };

const THREAD_ID = /^(?:[0-9a-f]{64}|import:(?:claudeAgent|codex|pi):[\w-]{1,96})$/i;
const MEETING_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
export const NOTCH_MAX_FILES = 10;

export function readNotchMessage(line: string): NotchMessage | null {
  let value: unknown;
  try { value = JSON.parse(line); } catch { return null; }
  if (!value || typeof value !== "object" || !("type" in value)) return null;
  const message = value as Record<string, unknown>;
  switch (message.type) {
    case "ready":
    case "toggle-window":
      return { type: message.type };
    case "open-thread":
      return typeof message.id === "string" && THREAD_ID.test(message.id) ? { type: "open-thread", id: message.id } : null;
    case "open-meeting":
      return typeof message.id === "string" && MEETING_ID.test(message.id) ? { type: "open-meeting", id: message.id } : null;
    case "snapshot":
      return typeof message.path === "string" && isAbsolute(message.path) ? { type: "snapshot", path: message.path } : null;
    case "attach": {
      const paths = message.paths;
      if (!Array.isArray(paths) || !paths.length || paths.length > NOTCH_MAX_FILES) return null;
      if (!paths.every((p): p is string => typeof p === "string" && p.length < 4096 && isAbsolute(p) && !p.includes("\0"))) return null;
      return { type: "attach", paths };
    }
    default:
      return null;
  }
}

export type NotchPathOptions = { isPackaged: boolean; resourcesPath?: string | null; env: NodeJS.ProcessEnv; appPath: string };

/** The helper binary and the folder with the character art, or null where there is no helper. */
export function resolveNotch(options: NotchPathOptions): { binary: string; art: string } | null {
  if (options.isPackaged && options.resourcesPath) {
    const folder = join(options.resourcesPath, "notch");
    return { binary: join(folder, "arca-notch"), art: folder };
  }
  const binary = options.env.ARCA_NOTCH_BIN?.trim() || join(options.appPath, "../notch/.build/release/arca-notch");
  return existsSync(binary) ? { binary, art: join(options.appPath, "../desktop/src/assets/character") } : null;
}

/** A character color from the window: #rrggbb or null (the original art). Anything else is dropped. */
export function readNotchColor(value: unknown): string | null | undefined {
  if (value === null) return null;
  return typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value) ? value.toLowerCase() : undefined;
}

/** "Show Arca in the notch": on unless the person turned it off. */
export function notchEnabled(file: string): boolean {
  try { return readFileSync(file, "utf8") !== "off"; }
  catch (error) { return (error as NodeJS.ErrnoException).code === "ENOENT"; }
}

export function saveNotchEnabled(file: string, value: boolean): void {
  writeFileSync(file, value ? "on" : "off", { mode: 0o600 });
}

export type NotchOptions = {
  binary: string;
  art: string;
  target: { port: number };
  bearer: string;
  language: "ko" | "en";
  /** The saved character color (#rrggbb); null keeps the art as drawn. */
  color?: string | null;
  onMessage: (message: NotchMessage) => void;
  log: (line: string) => void;
};

export type NotchControl = {
  /** A chat event arrived: the helper reads the daemon now instead of at its next tick. */
  refresh(): void;
  setLanguage(language: "ko" | "en"): void;
  setCharacter(color: string | null): void;
  stop(graceMs?: number): Promise<void>;
  readonly child: ChildProcess;
};

export function startNotch(options: NotchOptions): NotchControl {
  const child = spawn(options.binary, [], { stdio: ["pipe", "pipe", "pipe"] });
  const write = (message: object) => {
    if (child.stdin?.writable) child.stdin.write(JSON.stringify(message) + "\n");
  };
  child.stdin?.on("error", () => {});
  child.on("error", (error) => options.log(`notch helper failed to start: ${error.message}`));
  if (child.stdout) createInterface({ input: child.stdout }).on("line", (line) => {
    const message = readNotchMessage(line);
    if (message) options.onMessage(message);
  });
  if (child.stderr) createInterface({ input: child.stderr }).on("line", (line) => options.log(`notch: ${line}`));
  write({ type: "config", port: options.target.port, bearer: options.bearer, art: options.art, language: options.language, ...(options.color ? { color: options.color } : {}) });
  return {
    child,
    refresh: () => write({ type: "refresh" }),
    setLanguage: (language) => write({ type: "language", value: language }),
    setCharacter: (color) => write({ type: "character", color }),
    async stop(graceMs = 2000) {
      if (child.exitCode !== null || child.signalCode !== null) return;
      const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
      // Closing stdin is the helper's quit signal; SIGTERM only if it does not listen.
      child.stdin?.end();
      const timer = setTimeout(() => child.kill("SIGTERM"), graceMs);
      await exited;
      clearTimeout(timer);
    },
  };
}

/** Reads the dropped files for the renderer: regular files only, within the attachment limits. */
export function readDroppedFiles(paths: string[], maxBytes = 50 * 1024 * 1024): { name: string; bytes: Uint8Array<ArrayBuffer> }[] {
  const files: { name: string; bytes: Uint8Array<ArrayBuffer> }[] = [];
  for (const path of paths.slice(0, NOTCH_MAX_FILES)) {
    const info = statSync(path, { throwIfNoEntry: false });
    if (!info?.isFile() || info.size === 0 || info.size > maxBytes) continue;
    files.push({ name: path.split("/").pop() || "file", bytes: new Uint8Array(readFileSync(path)) });
  }
  return files;
}
