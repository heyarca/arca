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


it("does not forward the host-only Swift archive import route", async () => {
  const up = await startUpstream();
  const url = await startProxy(up.port);
  const response = await fetch(url + "/v3/meetings/import-swift?via=renderer", { method: "POST", body: "{}" });
  expect(response.status).toBe(404);
  expect(up.seen).toHaveLength(0);
});

it("does not forward the host-only desktop window visibility route", async () => {
  const up = await startUpstream();
  const url = await startProxy(up.port);
  const response = await fetch(url + "/desktop-window/visibility", {
    method: "POST",
    body: JSON.stringify({ visible: true }),
  });
  expect(response.status).toBe(404);
  expect(up.seen).toHaveLength(0);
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


it("forwards recording byte ranges and authentication only through the bundled local proxy", async () => {
  const seen: { range?: string; authorization?: string }[] = [];
  const track = Buffer.from([0x34, 0x12, 0x78, 0x56]);
  upstream = createServer((request, response) => {
    seen.push({ range: request.headers.range, authorization: request.headers.authorization });
    response.writeHead(206, {
      "content-type": "audio/wav", "accept-ranges": "bytes", "content-range": "bytes 44-47/48",
      "content-length": 4, "cache-control": "private, no-store",
    });
    if (request.method === "HEAD") response.end();
    else response.end(track);
  });
  await once(upstream.listen(0, "127.0.0.1"), "listening");
  const address = upstream.address();
  if (!address || typeof address === "string") throw new Error("missing upstream port");
  const path = "/v3/meetings/0f8fad5b-d9cb-469f-a165-70867728950e/audio.wav";
  const configured = await startProxy(address.port);
  expect((await fetch(configured + path, { headers: { origin: "null" } })).status).toBe(404);
  await proxy!.close();
  proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port: address.port }, bearer: "caller-secret", recordingMedia: true });
  const url = proxy.url + path;
  expect((await fetch(new URL(url).origin + path, { headers: { origin: "null" } })).status).toBe(404);
  expect((await fetch(url, { headers: { origin: "https://example.org" } })).status).toBe(404);
  expect((await fetch(url, { headers: { origin: "null", "sec-fetch-dest": "document" } })).status).toBe(403);
  expect(seen).toHaveLength(0);

  const preflight = await fetch(url, {
    method: "OPTIONS",
    headers: { origin: "null", "access-control-request-method": "GET", "access-control-request-headers": "range" },
  });
  expect(preflight.status).toBe(204);
  expect(preflight.headers.get("access-control-allow-origin")).toBe("null");
  expect(preflight.headers.get("access-control-allow-headers")).toBe("Range");
  const headers = { origin: "null", range: "bytes=44-47", authorization: "untrusted" };
  const response = await fetch(url, { headers });
  expect(response.status).toBe(206);
  expect(response.headers.get("accept-ranges")).toBe("bytes");
  expect(response.headers.get("content-range")).toBe("bytes 44-47/48");
  expect(response.headers.get("cache-control")).toBe("private, no-store");
  expect(Buffer.from(await response.arrayBuffer())).toEqual(track);
  const head = await fetch(url, { method: "HEAD", headers });
  expect(head.status).toBe(206);
  expect(head.headers.get("content-length")).toBe("4");
  expect(await head.text()).toBe("");
  expect(seen).toEqual(Array.from({ length: 2 }, () => ({ range: "bytes=44-47", authorization: "Bearer caller-secret" })));
});

it("confines cloud memory, including DELETE, to the private window and its exact routes", async () => {
  const { port, seen } = await startUpstream();
  const headers = { origin: "null", "x-arca-window": "1", "content-type": "application/json" };
  const base = "/v3/memory/cloud";
  const device = "/v3/meetings/0f8fad5b-d9cb-469f-a165-70867728950e/device-only";
  const configured = await startProxy(port);
  expect((await fetch(configured + base, { headers })).status).toBe(404);
  await proxy!.close();
  proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer: "secret", recordingMedia: true });
  const url = proxy.url;
  for (const [method, path] of [["GET", base], ["PUT", base], ["DELETE", base], ["GET", base + "/reads"],
    ["GET", base + "/export?format=md"], ["GET", base + "/export?format=json"], ["POST", device]] as const) {
    for (const denied of [{ origin: "null" }, { ...headers, origin: "https://example.invalid" }, { ...headers, "sec-fetch-dest": "iframe" }]) {
      expect((await fetch(url + path, { headers: denied, method })).ok).toBe(false);
    }
    const preflight = await fetch(url + path, { method: "OPTIONS", headers: { origin: "null", "access-control-request-method": method } });
    expect(preflight.status).toBe(204);
    expect(preflight.headers.get("access-control-allow-origin")).toBe("null");
    expect(preflight.headers.get("access-control-allow-methods")).toContain(method);
    const body = method === "DELETE" ? '{"everything":false}' : "";
    expect((await fetch(url + path, { method, headers, body: body || undefined })).ok).toBe(true);
    expect(seen.pop()).toEqual({ method, path, authorization: "Bearer secret", body });
  }
  for (const path of ["/v3/briefings/settings", base + "/reads", base + "/export?format=md", device]) {
    expect((await fetch(url + path, { method: "DELETE", headers })).ok).toBe(false);
    expect((await fetch(url + path, { method: "OPTIONS", headers: { ...headers, "access-control-request-method": "DELETE" } })).ok).toBe(false);
  }
  for (const path of [base + "/export?format=html", base + "/extra", device, "/v3/memory/%63loud"]) {
    expect((await fetch(url + path, { headers })).ok).toBe(false);
  }
  expect(seen).toEqual([]);
});
