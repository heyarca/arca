// The loopback proxy between the renderer and the arca-harnessd TCP endpoint.
//
// The renderer keeps calling plain fetch against the daemon's /v3 routes, but
// it cannot talk to 127.0.0.1:4733 directly: the daemon serves no CORS headers
// (native clients never needed them) and every TCP request carries a bearer
// caller secret that must not enter the renderer. This proxy binds 127.0.0.1
// only, forwards requests verbatim, injects the Authorization header, answers
// CORS preflights, and fails fast with a JSON error body when the daemon is
// unreachable - the UI sees the same ErrorBody codes the daemon itself emits.

import { randomBytes } from "node:crypto";
import { createServer, request as httpRequest, type IncomingMessage, type ServerResponse } from "node:http";
import type { HarnessTarget } from "./harnessEndpoint";
import { memoryMethods } from "./cloudMemoryRoutes";
import { SWIFT_IMPORT_PATH } from "./swiftArchiveRoute";
import { WINDOW_VISIBILITY_PATH } from "./chatWindowVisibilityRoute";

export type HarnessProxyOptions = {
  target: HarnessTarget;
  bearer: string | null;
  // The bundled private daemon owns recording media and cloud memory.
  recordingMedia?: boolean;
  // Ephemeral by default; the bound port is on the returned proxy.
  port?: number;
  // How long the proxy waits for the daemon to accept a connection before it
  // answers 503. Response streaming is never cut off: the bound only covers
  // the connect, not the lifetime of an SSE stream.
  connectTimeoutMs?: number;
};

export type HarnessProxy = { url: string; close(): Promise<void> };

const CORS_HEADERS: Record<string, string> = {
  "access-control-allow-origin": "*",
  // PUT is the briefing settings write (/v3/briefings/settings); a browser
  // preflights it from the file:// renderer, so it must be listed here.
  "access-control-allow-methods": "GET, POST, PUT, OPTIONS",
  "access-control-allow-headers": "Authorization, Content-Type, Last-Event-ID, Accept",
  "access-control-max-age": "600",
};

const RECORDING_MEDIA_PATH = /^\/v3\/meetings\/[^/?]+\/audio(?:\.wav)?(?:\?|$)/;
const RECORDING_CORS_HEADERS = {
  "access-control-allow-origin": "null",
  "access-control-allow-methods": "GET, HEAD, OPTIONS",
  "access-control-allow-headers": "Range",
  "access-control-expose-headers": "Accept-Ranges, Content-Range, Content-Length",
  "cache-control": "private, no-store",
};

// Headers that describe this hop, not the caller's intent, and must not be
// forwarded to the daemon.
const HOP_HEADERS = new Set(["x-arca-window", "host", "connection", "keep-alive", "transfer-encoding", "upgrade"]);

export function startHarnessProxy(options: HarnessProxyOptions): Promise<HarnessProxy> {
  const prefix = "/" + randomBytes(32).toString("hex");
  const server = createServer((clientRequest, clientResponse) => {
    const path = clientRequest.url ?? "";
    if (path !== prefix && !path.startsWith(prefix + "/")) {
      clientResponse.writeHead(404).end();
      return;
    }
    // The renderer only fetches data and images from here. A page or frame loaded from this address
    // could read the secret prefix from its own location and use the injected bearer, so refuse them.
    const dest = String(clientRequest.headers["sec-fetch-dest"] ?? "");
    if (["document", "iframe", "frame", "embed", "object"].includes(dest)) {
      clientResponse.writeHead(403).end();
      return;
    }
    clientRequest.url = path.slice(prefix.length) || "/";
    const methods = memoryMethods(clientRequest.url);
    const preflight = clientRequest.method === "OPTIONS";
    const method = preflight ? clientRequest.headers["access-control-request-method"] : clientRequest.method;
    try {
      const route = decodeURIComponent(new URL(clientRequest.url, "http://127.0.0.1").pathname);
      // Swift imports and the window state stay host-only. Never let an alternate spelling bypass the window check.
      if (route === SWIFT_IMPORT_PATH || route === WINDOW_VISIBILITY_PATH || (!methods && (method === "DELETE" ||
          route.startsWith("/v3/memory/cloud") || route.endsWith("/device-only")))) {
        clientResponse.writeHead(404).end();
        return;
      }
    } catch {
      clientResponse.writeHead(400).end();
      return;
    }
    if (methods && (!options.recordingMedia || options.target.host !== "127.0.0.1" ||
        clientRequest.headers.origin !== "null" || !methods.includes(String(method)) ||
        (!preflight && clientRequest.headers["x-arca-window"] !== "1"))) {
      clientResponse.writeHead(404).end();
      return;
    }
    const recording = RECORDING_MEDIA_PATH.test(clientRequest.url);
    if (recording && (!options.recordingMedia || options.target.host !== "127.0.0.1" || clientRequest.headers.origin !== "null")) {
      clientResponse.writeHead(404, { "cache-control": "private, no-store" }).end();
      return;
    }
    const responseHeaders = methods ? {
      "access-control-allow-origin": "null",
      "access-control-allow-methods": [...methods, "OPTIONS"].join(", "),
      "access-control-allow-headers": "Content-Type",
      "cache-control": "private, no-store",
    } : recording ? RECORDING_CORS_HEADERS : CORS_HEADERS;
    for (const [name, value] of Object.entries(responseHeaders)) clientResponse.setHeader(name, value);
    forward(clientRequest, clientResponse, options).catch(() => {
      if (!clientResponse.headersSent) {
        answerUnavailable(clientResponse);
      } else {
        clientResponse.destroy();
      }
    });
  });
  // Malformed requests must not crash the shell.
  server.on("clientError", (_error, socket) => socket.destroy());
  return new Promise((resolve, reject) => {
    // The loopback-only bind is structural: no host option exists.
    server.once("error", reject);
    server.listen(options.port ?? 0, "127.0.0.1", () => {
      server.off("error", reject);
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : options.port ?? 0;
      resolve({
        url: `http://127.0.0.1:${port}${prefix}`,
        close: () =>
          new Promise((done) => {
            server.close(() => done());
            // Active event streams can outlive the daemon and block app quit.
            server.closeAllConnections();
          }),
      });
    });
  });
}

async function forward(
  clientRequest: IncomingMessage,
  clientResponse: ServerResponse,
  options: HarnessProxyOptions,
): Promise<void> {
  if (clientRequest.method === "OPTIONS") {
    clientResponse.writeHead(204);
    clientResponse.end();
    return;
  }

  const headers: Record<string, string | string[]> = {};
  for (const [name, value] of Object.entries(clientRequest.headers)) {
    if (!HOP_HEADERS.has(name) && value !== undefined) headers[name] = value;
  }
  // The proxy is the auth boundary: the renderer never holds the caller
  // secret, so its Authorization header (if any) is never trusted. When the
  // shell has a secret every request carries it; without one no caller header
  // may leak through to the daemon.
  if (options.bearer) {
    headers.authorization = `Bearer ${options.bearer}`;
  } else {
    delete headers.authorization;
  }

  const upstream = httpRequest({
    host: options.target.host,
    port: options.target.port,
    method: clientRequest.method,
    path: clientRequest.url,
    headers,
  });

  // The connect bound: if the daemon does not accept within the timeout the
  // proxy answers 503 instead of hanging. Once headers arrive the bound is
  // lifted so long-lived SSE streams survive.
  const connectTimeoutMs = options.connectTimeoutMs ?? 2_000;
  const connectTimer = setTimeout(() => {
    upstream.destroy(new Error(`the harness endpoint did not accept within ${connectTimeoutMs}ms`));
  }, connectTimeoutMs);

  upstream.on("socket", (socket) => {
    if (socket.connecting) socket.once("connect", () => clearTimeout(connectTimer));
    else clearTimeout(connectTimer);
  });
  clientResponse.once("close", () => upstream.destroy());
  clientRequest.pipe(upstream);
  await new Promise<void>((resolve, reject) => {
    upstream.once("response", (upstreamResponse) => {
      clearTimeout(connectTimer);
      pumpResponse(clientRequest, clientResponse, upstreamResponse);
      resolve();
    });
    upstream.once("error", (error) => {
      clearTimeout(connectTimer);
      reject(error);
    });
  });
}

function pumpResponse(
  _clientRequest: IncomingMessage,
  clientResponse: ServerResponse,
  upstreamResponse: IncomingMessage,
): void {
  clientResponse.writeHead(
    upstreamResponse.statusCode ?? 502,
    // Status/message headers pass through; the CORS headers are already set.
    Object.fromEntries(
      Object.entries(upstreamResponse.headers).filter(([name]) => !name.startsWith("access-control-")),
    ),
  );
  // Streams (the run events SSE endpoint) flow chunk by chunk; never buffer.
  upstreamResponse.pipe(clientResponse);
  // SSE consumers handle an unexpected EOF as a disconnect. Finish the HTTP
  // framing so Chromium receives the buffered events and then a clean EOF.
  const events = upstreamResponse.headers["content-type"]?.startsWith("text/event-stream");
  upstreamResponse.on("error", () => {
    if (events) clientResponse.end();
    else clientResponse.destroy();
  });
  // A client that walks away must not keep the upstream stream alive.
  clientResponse.on("close", () => upstreamResponse.destroy());
}

// The JSON error body shape of the daemon's own gate, so renderer error
// handling stays uniform whether the failure happens in the daemon or before it.
function answerUnavailable(clientResponse: ServerResponse): void {
  clientResponse.writeHead(503, { "content-type": "application/json" });
  clientResponse.end(
    JSON.stringify({ code: "unavailable", message: "the harness daemon is not reachable" }),
  );
}
