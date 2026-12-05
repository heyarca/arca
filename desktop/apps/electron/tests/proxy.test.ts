// Proxy tests against a mock upstream HTTP server: bearer injection,
// preflight answers, fast 503 when the daemon is down, and SSE pass-through.

import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { startHarnessProxy, type HarnessProxy } from "../src/proxy";

function portOf(server: Server): Promise<number> {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      server.off("error", reject);
      resolve((server.address() as { port: number }).port);
    });
  });
}

describe("harness proxy", () => {
  let proxy: HarnessProxy | null = null;
  let upstream: Server | null = null;

  beforeEach(() => {
    proxy = null;
    upstream = null;
  });

  afterEach(async () => {
    await proxy?.close();
    if (upstream) await new Promise<void>((resolve) => upstream!.close(() => resolve()));
  });

  async function startUpstream(
    handler: (request: IncomingMessage, response: ServerResponse) => void,
  ): Promise<number> {
    upstream = createServer(handler);
    return portOf(upstream);
  }

  it("binds 127.0.0.1 only and forwards with the bearer injected", async () => {
    let seenAuthorization = "";
    const port = await startUpstream((request, response) => {
      seenAuthorization = String(request.headers.authorization ?? "");
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ runs: [] }));
    });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "test-caller-secret" });
    expect(proxy.url.startsWith("http://127.0.0.1:")).toBe(true);

    const response = await fetch(`${proxy.url}/v3/runs`);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ runs: [] });
    expect(seenAuthorization).toBe("Bearer test-caller-secret");
  });

  it("refuses page and frame loads, so a document never runs at an address holding the secret prefix", async () => {
    let reached = 0;
    const port = await startUpstream((_request, response) => { reached++; response.writeHead(200).end("<p>page</p>"); });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "test-caller-secret" });
    for (const dest of ["document", "iframe", "frame", "embed", "object"]) {
      const response = await fetch(`${proxy.url}/v3/chat/threads/t/renders/x`, { headers: { "sec-fetch-dest": dest } });
      expect(response.status, dest).toBe(403);
    }
    expect(reached).toBe(0);
    expect((await fetch(`${proxy.url}/v3/chat/threads/t/renders/x`, { headers: { "sec-fetch-dest": "empty" } })).status).toBe(200);
    expect((await fetch(`${proxy.url}/v3/chat/threads/t/attachments/a`, { headers: { "sec-fetch-dest": "image" } })).status).toBe(200);
  });

  it("replaces a caller Authorization header with the injected bearer", async () => {
    let seenAuthorization = "";
    const port = await startUpstream((request, response) => {
      seenAuthorization = String(request.headers.authorization ?? "");
      response.end("{}");
    });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "test-caller-secret" });
    await fetch(proxy.url, { headers: { authorization: "Bearer caller-sent" } });
    // The proxy is the auth boundary: the renderer never holds the caller
    // secret, so a renderer-supplied header is never forwarded.
    expect(seenAuthorization).toBe("Bearer test-caller-secret");
  });

  it("strips a caller Authorization header when the shell has no secret", async () => {
    let seenAuthorization: string | undefined;
    const port = await startUpstream((request, response) => {
      seenAuthorization = request.headers.authorization;
      response.end("{}");
    });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: null });
    await fetch(proxy.url, { headers: { authorization: "Bearer caller-sent" } });
    expect(seenAuthorization).toBeUndefined();
  });

  it("answers CORS preflights", async () => {
    const port = await startUpstream((_request, response) => response.end("unused"));
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: null });
    const response = await fetch(proxy.url, {
      method: "OPTIONS",
      headers: {
        "origin": "http://127.0.0.1:1421",
        "access-control-request-headers": "authorization,content-type,last-event-id",
      },
    });
    expect(response.status).toBe(204);
    expect(response.headers.get("access-control-allow-origin")).toBe("*");
    expect(response.headers.get("access-control-allow-headers")!.toLowerCase()).toContain("authorization");
  });

  it("adds CORS headers to forwarded responses", async () => {
    const port = await startUpstream((_request, response) => {
      response.writeHead(200);
      response.end("{}");
    });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: null });
    const response = await fetch(`${proxy.url}/v3/anything`);
    expect(response.headers.get("access-control-allow-origin")).toBe("*");
  });

  it("answers 503 with an error body when the daemon is unreachable", async () => {
    proxy = await startHarnessProxy({
      target: { host: "127.0.0.1", port: 1 },
      bearer: null,
      connectTimeoutMs: 400,
    });
    const startedAt = Date.now();
    const response = await fetch(`${proxy.url}/v3/runs`);
    const elapsed = Date.now() - startedAt;
    expect(response.status).toBe(503);
    expect(await response.json()).toEqual({
      code: "unavailable",
      message: "the harness daemon is not reachable",
    });
    expect(elapsed).toBeLessThan(5000);
  });

  it("streams SSE responses chunk by chunk", async () => {
    const port = await startUpstream((request, response) => {
      expect(request.url).toBe("/v3/runs/r-1/events");
      response.writeHead(200, { "content-type": "text/event-stream" });
      response.write(": keep-alive\n\n");
      response.write('event: snapshot\nid: 4\ndata: {"type":"snapshot"}\n\n');
      setTimeout(() => {
        response.write("event: end\ndata: {\"lastEventSequence\":4}\n\n");
        response.end();
      }, 80);
    });
    proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "test-caller-secret" });

    const response = await fetch(`${proxy.url}/v3/runs/r-1/events`);
    expect(response.headers.get("content-type")).toContain("text/event-stream");
    // Chunk boundaries are arbitrary; the point is that frames arrive while the
    // upstream is still open (no end-of-stream buffering).
    const reader = response.body!.getReader();
    const decoder = new TextDecoder();
    let received = "";
    while (!received.includes("snapshot")) {
      const next = await reader.read();
      expect(next.done).toBe(false);
      received += decoder.decode(next.value);
    }
    let rest = received;
    for (;;) {
      const next = await reader.read();
      if (next.done) break;
      rest += decoder.decode(next.value);
    }
    expect(rest).toContain("lastEventSequence");
  });
});
