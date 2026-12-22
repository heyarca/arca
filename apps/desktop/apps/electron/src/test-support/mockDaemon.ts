// An in-process mock of the arca-harnessd tcp endpoint with the same /v3 wire
// behavior the daemon tests assert: bearer authentication, the server proof,
// ErrorBody JSON errors, and 201/200/409 idempotent creation. No real network
// beyond 127.0.0.1 and no real accounts or recordings.

import { createServer, type IncomingHttpHeaders, type Server, type ServerResponse } from "node:http";
import { createHmac } from "node:crypto";
import type { AddressInfo } from "node:net";

export interface RecordedRequest {
  method: string;
  path: string;
  headers: IncomingHttpHeaders;
  body: unknown;
}

export interface MockIdentity { issuer: string; userId: string }

interface RunSummary {
  runId: string;
  projectId: string;
  threadId: string | null;
  state: string;
  lastEventSequence: number;
  createdAt: string;
  updatedAt: string;
}

interface MockRun {
  summary: RunSummary;
  keys: Map<string, string>;
}

const at = "2026-11-26T09:00:00Z";

function testRunSummary(runId: string): RunSummary {
  return {
    runId,
    projectId: "p1",
    threadId: null,
    state: "accepted",
    lastEventSequence: 0,
    createdAt: at,
    updatedAt: at,
  };
}

export class MockDaemon {
  readonly token: string;
  readonly identity: MockIdentity;
  readonly requested: RecordedRequest[] = [];
  #server: Server | null = null;
  #runs = new Map<string, MockRun>();
  #nextRun = 1;

  constructor(options: { token?: string; identity?: MockIdentity } = {}) {
    this.token = options.token ?? "mock-caller-secret-0123456789abcdef";
    this.identity = options.identity ?? { issuer: "https://arca.test", userId: "user-1" };
  }

  async start(): Promise<string> {
    const server = createServer((request, response) => {
      void this.#handle(request, response);
    });
    this.#server = server;
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject);
      server.listen(0, "127.0.0.1", resolve);
    });
    const { port } = server.address() as AddressInfo;
    return `http://127.0.0.1:${port}`;
  }

  async stop(): Promise<void> {
    const server = this.#server;
    if (server === null) return;
    this.#server = null;
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }

  seedRun(summary: RunSummary = testRunSummary("run-1")): RunSummary {
    const stored: MockRun = { summary, keys: new Map() };
    this.#runs.set(summary.runId, stored);
    return summary;
  }

  async #handle(request: import("node:http").IncomingMessage, response: ServerResponse): Promise<void> {
    const path = request.url ?? "/";
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    const rawBody = Buffer.concat(chunks).toString("utf8");
    let body: unknown = null;
    try {
      body = rawBody === "" ? null : JSON.parse(rawBody);
    } catch {
      body = rawBody;
    }
    this.requested.push({ method: request.method ?? "GET", path, headers: request.headers, body });

    const [pathname, query = ""] = path.split("?");
    if (pathname === "/v3/identity") {
      this.#identity(response, query, request.headers.authorization);
      return;
    }
    if (!this.#authorized(request.headers.authorization)) {
      this.#json(response, 401, { code: "unauthorized", message: "authentication required" });
      return;
    }
    if (pathname === "/v3/runs") {
      if (request.method === "POST") {
        this.#createRun(response, body);
        return;
      }
      const runs = [...this.#runs.values()]
        .sort((left, right) => right.summary.createdAt.localeCompare(left.summary.createdAt))
        .map((stored) => ({ run: stored.summary, title: null }));
      this.#json(response, 200, { runs });
      return;
    }
    this.#json(response, 404, { code: "notFound", message: "no route for this path" });
  }

  #authorized(header: IncomingHttpHeaders["authorization"]): boolean {
    return header === `Bearer ${this.token}`;
  }

  #identity(response: ServerResponse, query: string, authorization: IncomingHttpHeaders["authorization"]): void {
    const challenge = new URLSearchParams(query).get("challenge");
    if (challenge !== null) {
      const proof = createHmac("sha256", this.token).update(`harnessd-server${challenge}`).digest("hex");
      this.#json(response, 200, { proof });
      return;
    }
    if (!this.#authorized(authorization)) {
      this.#json(response, 401, { code: "unauthorized", message: "authentication required" });
      return;
    }
    this.#json(response, 200, this.identity);
  }

  #createRun(response: ServerResponse, body: unknown): void {
    const request = body as { projectId?: string; text?: string; idempotencyKey?: string } | null;
    if (request === null || typeof request.idempotencyKey !== "string") {
      this.#json(response, 400, { code: "badRequest", message: "invalid body" });
      return;
    }
    for (const stored of this.#runs.values()) {
      const existing = stored.keys.get(request.idempotencyKey);
      if (existing === undefined) continue;
      if (existing === `${request.projectId}:${request.text}`) {
        this.#json(response, 200, stored.summary);
        return;
      }
      this.#json(response, 409, { code: "idempotencyConflict", message: "the idempotency key was already used with a different body" });
      return;
    }
    const runId = `run-${this.#nextRun}`;
    this.#nextRun += 1;
    const summary = testRunSummary(runId);
    this.seedRun(summary);
    this.#runs.get(runId)?.keys.set(request.idempotencyKey, `${request.projectId}:${request.text}`);
    this.#json(response, 201, summary);
  }

  #json(response: ServerResponse, status: number, body: unknown): void {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  }
}
