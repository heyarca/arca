// Daemon endpoint parsing: tcp.listen shapes, caller secret file reads, and
// the config path resolution. All secrets in these tests are fake values.

import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { parseListenAddress, readDaemonEndpoint, resolveConfigPath, DEFAULT_HARNESS_TARGET } from "../src/harnessEndpoint";

describe("parseListenAddress", () => {
  it("keeps the documented default", () => {
    expect(parseListenAddress(null)).toEqual(DEFAULT_HARNESS_TARGET);
    expect(parseListenAddress(undefined)).toEqual(DEFAULT_HARNESS_TARGET);
    expect(parseListenAddress("")).toEqual(DEFAULT_HARNESS_TARGET);
  });

  it("parses literal IPv4 listen values", () => {
    expect(parseListenAddress("127.0.0.1:4733")).toEqual({ host: "127.0.0.1", port: 4733 });
    expect(parseListenAddress("127.0.0.5:5100")).toEqual({ host: "127.0.0.5", port: 5100 });
  });

  it("parses bracketed IPv6 listen values", () => {
    expect(parseListenAddress("[::1]:4733")).toEqual({ host: "::1", port: 4733 });
  });

  it("falls back to the default on malformed values", () => {
    expect(parseListenAddress("not-an-address")).toEqual(DEFAULT_HARNESS_TARGET);
  });
});

describe("readDaemonEndpoint", () => {
  let workspace = "";

  beforeEach(() => {
    workspace = mkdtempSync(join(tmpdir(), "arca-endpoint-"));
  });

  afterEach(() => {
    rmSync(workspace, { recursive: true, force: true });
  });

  it("reads tcp.listen and the caller secret file", () => {
    const secretPath = join(workspace, "caller-secret");
    writeFileSync(secretPath, "test-caller-secret-value\n");
    const configPath = join(workspace, "harnessd.json");
    writeFileSync(
      configPath,
      JSON.stringify({ tcp: { listen: "127.0.0.1:5000" }, auth: { callerSecretFile: secretPath } }),
    );
    const endpoint = readDaemonEndpoint(configPath);
    expect(endpoint.target).toEqual({ host: "127.0.0.1", port: 5000 });
    expect(endpoint.callerSecret).toBe("test-caller-secret-value");
  });

  it("yields the default target when tcp is absent", () => {
    const configPath = join(workspace, "harnessd.json");
    writeFileSync(configPath, JSON.stringify({ issuer: "https://arca.invalid" }));
    expect(readDaemonEndpoint(configPath).target).toEqual(DEFAULT_HARNESS_TARGET);
  });

  it("keeps the secret null when the file is missing", () => {
    const configPath = join(workspace, "harnessd.json");
    writeFileSync(
      configPath,
      JSON.stringify({ auth: { callerSecretFile: join(workspace, "missing") } }),
    );
    expect(readDaemonEndpoint(configPath).callerSecret).toBeNull();
  });
});

describe("resolveConfigPath", () => {
  it("prefers the dev override", () => {
    expect(resolveConfigPath({ ARCA_HARNESSD_CONFIG: "/tmp/dev/harnessd.json" })).toBe(
      "/tmp/dev/harnessd.json",
    );
  });

  it("falls back to the per-user config location", () => {
    const path = resolveConfigPath({});
    expect(path).toContain("Library/Application Support/Arca/harnessd/config.json");
  });
});
