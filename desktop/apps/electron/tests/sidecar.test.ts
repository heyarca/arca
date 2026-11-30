// Sidecar lifecycle tests against the fake-harnessd fixture: binary
// resolution, endpoint readiness, and the SIGTERM -> SIGKILL ladder. No real
// daemon, accounts, or endpoints.

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:http";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { resolveSidecarBinary, shutdownSidecar, spawnSidecar, waitForEndpoint } from "../src/sidecar";

const fixturePath = join(import.meta.dirname, "fixtures/fake-harnessd.mjs");

async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as { port: number }).port;
  await new Promise<void>((resolve) => server.close(() => resolve()));
  return port;
}

describe("resolveSidecarBinary", () => {
  it("prefers the dev override", () => {
    const resolved = resolveSidecarBinary({
      isPackaged: true,
      resourcesPath: "/resources",
      env: { ARCA_HARNESSD_BIN: "/dev/build/arca-harnessd" },
      workspaceTargetDir: "/workspace/target",
    });
    expect(resolved).toBe("/dev/build/arca-harnessd");
  });

  it("uses extraResources when packaged", () => {
    const resolved = resolveSidecarBinary({
      isPackaged: true,
      resourcesPath: "/Applications/Arca.app/Contents/Resources",
      env: {},
      workspaceTargetDir: "/workspace/target",
    });
    expect(resolved).toBe("/Applications/Arca.app/Contents/Resources/harnessd/arca-harnessd");
  });

  it("falls back to an existing workspace debug build", () => {
    const workspace = mkdtempSync(join(tmpdir(), "arca-sidecar-"));
    try {
      mkdirSync(join(workspace, "debug"), { recursive: true });
      writeFileSync(join(workspace, "debug", "arca-harnessd"), "");
      const resolved = resolveSidecarBinary({
        isPackaged: false,
        env: {},
        workspaceTargetDir: workspace,
      });
      expect(resolved).toBe(join(workspace, "debug", "arca-harnessd"));
    } finally {
      rmSync(workspace, { recursive: true, force: true });
    }
  });

  it("returns null when nothing exists", () => {
    const resolved = resolveSidecarBinary({
      isPackaged: false,
      env: {},
      workspaceTargetDir: join(tmpdir(), "arca-missing-target"),
    });
    expect(resolved).toBeNull();
  });
});

describe("sidecar lifecycle", () => {
  let workspace = "";
  let configPath = "";
  let port = 0;

  beforeEach(async () => {
    workspace = mkdtempSync(join(tmpdir(), "arca-sidecar-"));
    port = await freePort();
    configPath = join(workspace, "harnessd.json");
  });

  afterEach(() => {
    rmSync(workspace, { recursive: true, force: true });
  });

  function writeConfig(ignoreSigterm = false): void {
    writeFileSync(
      configPath,
      JSON.stringify({
        tcp: { listen: `127.0.0.1:${port}` },
        databasePath: join(workspace, "harness.db"),
        ignoreSigterm,
      }),
    );
  }

  it("the spawned sidecar makes the endpoint ready", async () => {
    writeConfig();
    const logs: string[] = [];
    const child = spawnSidecar({ binaryPath: fixturePath, configPath, onLog: (line) => logs.push(line) });
    try {
      const ready = await waitForEndpoint({ host: "127.0.0.1", port }, { timeoutMs: 5000, pollMs: 100 });
      expect(ready).toBe(true);
      expect(logs.some((line) => line.includes("listening"))).toBe(true);
    } finally {
      await shutdownSidecar(child, 2000);
    }
    expect(child.exitCode !== null || child.signalCode !== null).toBe(true);
  });

  it("an endpoint nobody serves is never ready", async () => {
    writeConfig();
    const ready = await waitForEndpoint({ host: "127.0.0.1", port }, { timeoutMs: 400, pollMs: 100 });
    expect(ready).toBe(false);
  });

  it("SIGTERM stops the sidecar", async () => {
    writeConfig();
    const child = spawnSidecar({ binaryPath: fixturePath, configPath });
    const stopped = shutdownSidecar(child, 5000);
    const exited = new Promise<void>((resolve) => child.once("exit", resolve));
    await Promise.all([stopped, exited]);
    expect(child.signalCode).toBe("SIGTERM");
  });

  it("SIGKILL escalates past a sidecar that ignores SIGTERM", async () => {
    writeConfig(true);
    const child = spawnSidecar({ binaryPath: fixturePath, configPath });
    await waitForEndpoint({ host: "127.0.0.1", port }, { timeoutMs: 5000, pollMs: 100 });
    const stopped = shutdownSidecar(child, 300);
    const exited = new Promise<void>((resolve) => child.once("exit", resolve));
    await Promise.all([stopped, exited]);
    expect(child.signalCode).toBe("SIGKILL");
  });
});
