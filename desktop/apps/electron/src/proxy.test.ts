// Regression tests for the real loopback proxy the renderer talks to: a
// cross-origin PUT (the briefing settings route) triggers a CORS preflight,
// so a real OPTIONS must permit PUT and a real PUT must reach the daemon
// with the injected bearer. Loopback servers only; no external network.

import { createServer, type Server } from "node:http";
import { once } from "node:events";
import { afterEach, describe, expect, it } from "vitest";
import { startHarnessProxy } from "./proxy";

let upstream: Server | null = null;
let proxy: { url: string; close(): Promise<void> } | null = null;

afterEach(async () => {
  await proxy?.close();
  proxy = null;
  if (upstream !== null) {
    upstream.closeAllConnections();
    await new Promise<void>((done) => upstream!.close(() => done()));
    upstream = null;
  }
});

async function startUpstream() {
  const seen: { method: string; path: string; authorization: string | undefined; body: string }[] = [];
  const server = createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk) => chunks.push(chunk as Buffer));
    request.on("end", () => {
      seen.push({
        method: request.method ?? "",
        path: request.url ?? "",
        authorization: request.headers.authorization,
        body: Buffer.concat(chunks).toString("utf8"),
      });
      response.writeHead(200, { "content-type": "application/json" });
      response.end("{}");
    });
  });
  await once(server.listen(0, "127.0.0.1"), "listening");
  upstream = server;
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("missing upstream port");
  return { seen, port: address.port };
}

async function startProxy(port: number) {
  proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "caller-secret" });
  return proxy.url;
}

describe("harness proxy CORS for the briefing settings PUT", () => {
  it("answers a real preflight with PUT allowed", async () => {
    const url = await startProxy(await startUpstream().then((up) => up.port));
    const preflight = await fetch(url + "/v3/briefings/settings", {
      method: "OPTIONS",
      headers: { origin: "null", "access-control-request-method": "PUT" },
    });
    expect(preflight.status).toBe(204);
    const methods = preflight.headers.get("access-control-allow-methods") ?? "";
    expect(methods).toContain("PUT");
    expect(methods).toContain("GET");
    expect(methods).toContain("POST");
    expect(methods).toContain("OPTIONS");
    expect(preflight.headers.get("access-control-allow-origin")).toBe("*");
    expect(preflight.headers.get("access-control-allow-headers")).toContain("Authorization");
  });

  it("forwards a real PUT to the daemon with the injected bearer", async () => {
    const up = await startUpstream();
    const url = await startProxy(up.port);
    const body = JSON.stringify({ expectedRevision: 7, settings: {} });
    const response = await fetch(url + "/v3/briefings/settings", {
      method: "PUT",
      headers: { "content-type": "application/json", origin: "null" },
      body,
    });
    expect(response.status).toBe(200);
    expect(up.seen).toHaveLength(1);
    expect(up.seen[0]?.method).toBe("PUT");
    expect(up.seen[0]?.path).toBe("/v3/briefings/settings");
    expect(up.seen[0]?.body).toBe(body);
    // The proxy is the auth boundary: the caller's own header never passes through.
    expect(up.seen[0]?.authorization).toBe("Bearer caller-secret");
  });
});


it("delivers buffered terminal events before EOF when the daemon disconnects", async () => {
  upstream = createServer((_request, response) => {
    response.writeHead(200, { "content-type": "text/event-stream" });
    response.write('event: terminal\ndata: {"type":"output"}\n\n');
  });
  await once(upstream.listen(0, "127.0.0.1"), "listening");
  const address = upstream.address();
  if (!address || typeof address === "string") throw new Error("missing upstream port");
  const response = await fetch(await startProxy(address.port) + "/v3/chat/terminal/scratch/stream");
  const reader = response.body!.getReader();
  expect(new TextDecoder().decode((await reader.read()).value)).toContain("event: terminal");
  upstream.closeAllConnections();
  await expect(reader.read()).resolves.toMatchObject({ done: true });
});

it("closes an active event stream when quitting even if the upstream stays open", async () => {
  upstream = createServer((_request, response) => {
    response.writeHead(200, { "content-type": "text/event-stream" });
    response.write("event: ready\\n\\n");
  });
  await once(upstream.listen(0, "127.0.0.1"), "listening");
  const address = upstream.address();
  if (!address || typeof address === "string") throw new Error("missing upstream port");
  const response = await fetch(await startProxy(address.port) + "/v3/events");
  const reader = response.body!.getReader();
  const first = await reader.read();
  expect(new TextDecoder().decode(first.value)).toContain("event: ready");
  try {
    await Promise.race([
      proxy!.close(),
      new Promise<never>((_, reject) => {
        const timer = setTimeout(() => reject(new Error("Proxy still open after quit")), 750);
        timer.unref();
      }),
    ]);
  } finally {
    await reader.cancel().catch(() => {});
  }
});
