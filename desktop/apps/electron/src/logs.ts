// Log files for support: what the shell and the private daemon print, kept in one folder the
// Settings page can open (the engine's output arrives in daemon.log through the daemon's stderr).
// Two generations of at most 5 MiB per file, owner-only, one line at a time.

import { appendFileSync, mkdirSync, renameSync, statSync } from "node:fs";
import { join } from "node:path";

const LIMIT = 5 * 1024 * 1024;
const LINE_LIMIT = 4000;

// Tokens and keys must never reach a file a person may attach to a bug report.
const SECRET = /\b(?:sk-[A-Za-z0-9_-]{16,}|d1\.[\w-]{8,}\.[\w-]{8,}|gh[pousr]_[A-Za-z0-9]{20,}|Bearer\s+[\w.~+/-]{16,})/g;
export const redact = (line: string): string => line.replace(SECRET, "<redacted>").slice(0, LINE_LIMIT);

export function createLogs(dir: string, now: () => Date = () => new Date()) {
  let ready = false;
  const size = new Map<string, number>();
  function write(name: string, line: string): void {
    try {
      if (!ready) { mkdirSync(dir, { recursive: true, mode: 0o700 }); ready = true; }
      const path = join(dir, name);
      let bytes = size.get(name);
      if (bytes === undefined) bytes = statSync(path, { throwIfNoEntry: false })?.size ?? 0;
      if (bytes > LIMIT) { renameSync(path, path + ".1"); bytes = 0; }
      const text = `${now().toISOString()} ${redact(line)}\n`;
      appendFileSync(path, text, { mode: 0o600 });
      size.set(name, bytes + Buffer.byteLength(text));
    } catch { /* a full disk must not stop the app */ }
  }
  return { dir, write };
}
export type Logs = ReturnType<typeof createLogs>;
