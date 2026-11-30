// What the Electron shell needs to know about the arca-harnessd daemon: where
// the loopback TCP endpoint listens and which bearer secret authenticates it.
// The daemon validates its config strictly on its own; this read is only
// advisory and never becomes the source of truth for the daemon itself.

import { readFileSync } from "node:fs";
import { homedir } from "node:os";

export type HarnessTarget = { host: string; port: number };

// The loopback endpoint contract: clients use the literal 127.0.0.1, and the
// daemon defaults its tcp.listen to 127.0.0.1:4733.
export const DEFAULT_HARNESS_TARGET: HarnessTarget = { host: "127.0.0.1", port: 4733 };

// Parses the daemon's `tcp.listen` value: "127.0.0.1:4733" or "[::1]:4733".
export function parseListenAddress(raw?: string | null): HarnessTarget {
  if (!raw) return { ...DEFAULT_HARNESS_TARGET };
  const bracketed = /^\[([^\]]+)\]:(\d+)$/.exec(raw);
  if (bracketed) return { host: bracketed[1]!, port: Number(bracketed[2]) };
  const plain = /^([^:]+):(\d+)$/.exec(raw);
  if (plain) return { host: plain[1]!, port: Number(plain[2]) };
  return { ...DEFAULT_HARNESS_TARGET };
}

export type DaemonEndpoint = { target: HarnessTarget; callerSecret: string | null };

// Reads tcp.listen and auth.callerSecretFile out of the daemon config. A secret
// file that cannot be read stays null: the proxy then forwards unauthenticated
// requests and every v3 call fails with the daemon's own 401.
export function readDaemonEndpoint(configPath: string): DaemonEndpoint {
  const config = JSON.parse(readFileSync(configPath, "utf8")) as {
    tcp?: { listen?: string } | null;
    auth?: { callerSecretFile?: string } | null;
  };
  const target = parseListenAddress(config.tcp?.listen);
  let callerSecret: string | null = null;
  const secretFile = config.auth?.callerSecretFile;
  if (secretFile) {
    try {
      callerSecret = readFileSync(secretFile, "utf8").trim() || null;
    } catch {
      callerSecret = null;
    }
  }
  return { target, callerSecret };
}

// Dev override first; the packaged default is the documented per-user config
// location that launchd deployments also use.
export function resolveConfigPath(env: NodeJS.ProcessEnv): string {
  const override = env.ARCA_HARNESSD_CONFIG?.trim();
  return override || `${homedir()}/Library/Application Support/Arca/harnessd/config.json`;
}
