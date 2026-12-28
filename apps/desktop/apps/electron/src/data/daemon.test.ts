import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DaemonClient, createSseParser, errorOf } from "./daemon";
import { MockDaemon } from "../test-support/mockDaemon";

describe("DaemonClient", () => {
  let daemon: MockDaemon;
  let baseUrl: string;

  beforeEach(async () => {
    daemon = new MockDaemon();
    baseUrl = await daemon.start();
  });

  afterEach(async () => {
    await daemon.stop();
  });

  const client = (overrides: Partial<ConstructorParameters<typeof DaemonClient>[0]> = {}) =>
    new DaemonClient({
      baseUrl,
      bearer: async () => daemon.token,
      ...overrides,
    });

  it("lists runs with the bearer header", async () => {
    daemon.seedRun();
    const runs = await client().json("GET", "/v3/runs");
    expect(runs).toEqual({ runs: [{ run: expect.objectContaining({ runId: "run-1" }), title: null }] });
    const request = daemon.requested.at(-1);
    expect(request?.method).toBe("GET");
    expect(request?.path).toBe("/v3/runs");
    expect(request?.headers.authorization).toBe(`Bearer ${daemon.token}`);
  });

  it("creates a run with a camelCase body and accepts 201 and replayed 200", async () => {
    const first = await client().json("POST", "/v3/runs", { projectId: "p1", text: "Ship it", idempotencyKey: "k1" });
    expect(first).toMatchObject({ runId: "run-1", state: "accepted" });
    const second = await client().json("POST", "/v3/runs", { projectId: "p1", text: "Ship it", idempotencyKey: "k1" });
    expect(second).toMatchObject({ runId: "run-1" });
    const posts = daemon.requested.filter((request) => request.method === "POST");
    expect(posts).toHaveLength(2);
    expect(posts[0]?.body).toEqual({ projectId: "p1", text: "Ship it", idempotencyKey: "k1" });
  });

  it("refuses a reused idempotency key with a different body", async () => {
    await client().json("POST", "/v3/runs", { projectId: "p1", text: "Ship it", idempotencyKey: "k1" });
    await expect(
      client().json("POST", "/v3/runs", { projectId: "p1", text: "Different", idempotencyKey: "k1" }),
    ).rejects.toEqual({ code: "idempotencyConflict", message: expect.any(String) });
  });

  it("throws the daemon ErrorBody for a missing route", async () => {
    await expect(client().json("GET", "/v3/runs/run-missing")).rejects
      .toEqual({ code: "notFound", message: "no route for this path" });
  });

  it("throws unauthorized when the caller secret is wrong", async () => {
    await expect(
      new DaemonClient({ baseUrl, bearer: async () => "wrong-secret-wrong-secret-wrong-secret" }).json("GET", "/v3/runs"),
    ).rejects.toEqual({ code: "unauthorized", message: "authentication required" });
  });

  it("maps transport failures to unavailable", async () => {
    const dead = new DaemonClient({ baseUrl: "http://127.0.0.1:9", bearer: async () => "secret" });
    await expect(dead.json("GET", "/v3/runs")).rejects.toEqual({ code: "unavailable", message: "" });
  });

  it("verifies the server proof before any bearer leaves the process", async () => {
    const verifying = client({ verifyServer: true });
    await verifying.json("GET", "/v3/runs");
    expect(daemon.requested).toHaveLength(2);
    const proof = daemon.requested[0];
    expect(proof?.path).toMatch(/^\/v3\/identity\?challenge=[0-9a-f]{64}$/);
    expect(proof?.headers.authorization).toBeUndefined();
    expect(daemon.requested[1]?.headers.authorization).toBe(`Bearer ${daemon.token}`);
  });

  it("refuses a daemon that cannot produce the proof", async () => {
    const rogue = new MockDaemon({ token: "rogue-secret-rogue-secret-rogue-secret-1234" });
    const rogueUrl = await rogue.start();
    try {
      const verifying = new DaemonClient({ baseUrl: rogueUrl, bearer: async () => daemon.token, verifyServer: true });
      await expect(verifying.json("GET", "/v3/runs")).rejects.toMatchObject({ code: "identityMismatch" });
      expect(daemon.requested).toHaveLength(0);
    } finally {
      await rogue.stop();
    }
  });

  it("fences the daemon identity against the signed-in owner", async () => {
    const fenced = client({
      expectedIdentity: async () => ({ issuer: "https://other.test", userId: "user-2" }),
    });
    await expect(fenced.json("GET", "/v3/runs")).rejects.toEqual({ code: "identityMismatch", message: "" });
    const before = daemon.requested.length;
    const matching = client({
      expectedIdentity: async () => ({ ...daemon.identity }),
    });
    await expect(matching.json("GET", "/v3/runs")).resolves.toBeDefined();
    expect(daemon.requested[before]?.path).toBe("/v3/identity");
    expect(daemon.requested[before + 1]?.path).toBe("/v3/runs");
  });

  it("maps non-JSON error bodies through the status fallback", () => {
    expect(errorOf(404, "<html>")).toEqual({ code: "notFound", message: "" });
    expect(errorOf(410, "expired")).toEqual({ code: "approvalExpired", message: "" });
    expect(errorOf(503, "")).toEqual({ code: "unavailable", message: "" });
    expect(errorOf(599, "")).toEqual({ code: "internal", message: "" });
  });

  it("parses CRLF frames, comments and multiline data", () => {
    const events: { name: string | null; id: string | null; data: string }[] = [];
    const parser = createSseParser((event) => events.push(event));
    parser.push(new TextEncoder().encode(": keep-alive\r\n\r\nevent: run-event\r\nid: 1\r\ndata: {\"a\":1}\r\n\r\n"));
    parser.push(new TextEncoder().encode("event: snapshot\ndata: first\ndata: second\n\n"));
    parser.flush();
    expect(events).toEqual([
      { name: "run-event", id: "1", data: '{"a":1}' },
      { name: "snapshot", id: null, data: "first\nsecond" },
    ]);
  });
});
