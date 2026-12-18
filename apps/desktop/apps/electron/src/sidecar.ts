// The arca-harnessd sidecar: spawn it against the daemon config, wait for its
// loopback endpoint to accept connections, and stop it with SIGTERM before
// SIGKILL. Everything here is plain Node so the vitest suite can exercise it
// against a fixture binary without Electron.

import { spawn, type ChildProcess } from "node:child_process";
import { createInterface } from "node:readline";
import { connect } from "node:net";
import { existsSync } from "node:fs";
import { join } from "node:path";
import type { HarnessTarget } from "./harnessEndpoint";

// The packaged sidecar lives under Contents/Resources/harnessd (extraResources);
// dev points at the workspace build through ARCA_HARNESSD_BIN or falls back to
// the debug build. null means the shell runs without a daemon.
export type SidecarPathOptions = {
  isPackaged: boolean;
  resourcesPath?: string | null;
  env: NodeJS.ProcessEnv;
  workspaceTargetDir?: string | null;
};

export function resolveSidecarBinary(options: SidecarPathOptions): string | null {
  const override = options.env.ARCA_HARNESSD_BIN?.trim();
  if (override) return override;
  if (options.isPackaged && options.resourcesPath) {
    return join(options.resourcesPath, "harnessd", "arca-harnessd");
  }
  if (!options.workspaceTargetDir) return null;
  const devBinary = join(options.workspaceTargetDir, "debug", "arca-harnessd");
  return existsSync(devBinary) ? devBinary : null;
}

export type SpawnSidecarOptions = {
  binaryPath: string;
  configPath: string;
  onLog?: (line: string) => void;
};

// Startup lines go to stderr (the crate README documents that), but both
// streams are forwarded so a failing daemon explains itself in the app log.
export function spawnSidecar(options: SpawnSidecarOptions): ChildProcess {
  const child = spawn(options.binaryPath, ["--config", options.configPath], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  const onLog = options.onLog;
  if (!onLog) return child;
  for (const stream of [child.stdout, child.stderr]) {
    if (!stream) continue;
    createInterface({ input: stream }).on("line", (line) => onLog(line));
  }
  return child;
}

export type WaitForEndpointOptions = { timeoutMs?: number; pollMs?: number };

// The daemon serves no /health route; readiness is a TCP connection that is
// accepted on the loopback endpoint. That also covers an already running
// daemon (for example under launchd) owning the port: the endpoint answers, so
// the shell attaches to it instead of failing its own spawn.
export async function waitForEndpoint(
  target: HarnessTarget,
  options: WaitForEndpointOptions = {},
): Promise<boolean> {
  const deadline = Date.now() + (options.timeoutMs ?? 10_000);
  const pollMs = options.pollMs ?? 250;
  for (;;) {
    if (await probeEndpoint(target)) return true;
    if (Date.now() >= deadline) return false;
    await new Promise((resolve) => setTimeout(resolve, pollMs));
  }
}

function probeEndpoint(target: HarnessTarget): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = connect({ host: target.host, port: target.port });
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => {
      socket.destroy();
      resolve(false);
    });
  });
}

// SIGTERM, wait graceMs for a clean exit, then SIGKILL. The daemon's own
// shutdown drains under a deadline; the kill ladder only caps it.
export async function shutdownSidecar(child: ChildProcess, graceMs = 5_000): Promise<void> {
  if (hasExited(child)) return;
  child.kill("SIGTERM");
  if (await waitForExit(child, graceMs)) return;
  child.kill("SIGKILL");
  await waitForExit(child, graceMs);
}

function hasExited(child: ChildProcess): boolean {
  return child.exitCode !== null || child.signalCode !== null;
}

function waitForExit(child: ChildProcess, ms: number): Promise<boolean> {
  if (hasExited(child)) return Promise.resolve(true);
  return new Promise((resolve) => {
    const timer = setTimeout(finish, ms);
    child.once("exit", finish);
    function finish(): void {
      clearTimeout(timer);
      child.off("exit", finish);
      resolve(hasExited(child));
    }
  });
}
