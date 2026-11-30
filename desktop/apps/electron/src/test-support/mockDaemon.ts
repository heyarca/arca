// An in-process mock of the arca-harnessd tcp endpoint with the same /v3 wire
// behavior the daemon tests assert: bearer authentication, ErrorBody JSON
// errors, 201/200 idempotent run creation, 409 conflicts, and Server-Sent
// Events with `run-event`/`snapshot`/`end` frames carrying sequence ids. No
// real network beyond 127.0.0.1 and no real accounts or recordings.

import { createServer, type IncomingHttpHeaders, type Server, type ServerResponse } from "node:http";
import { createHmac } from "node:crypto";
import type { AddressInfo } from "node:net";
import type { ApprovalSummary, RunEvent, RunSummary } from "../../../desktop/src/data/harness";

export interface RecordedRequest {
  method: string;
  path: string;
  headers: IncomingHttpHeaders;
  body: unknown;
}

export interface MockIdentity { issuer: string; userId: string }

export type EventsMode = "normal" | "hangOpen" | "dropAfterFirst";

interface MockRun {
  summary: RunSummary;
  events: RunEvent[];
  keys: Map<string, string>;
}

const at = "2026-11-26T09:00:00Z";

export function testRunSummary(runId: string, state: RunSummary["state"] = "accepted", lastEventSequence = 0): RunSummary {
  return {
    runId,
    projectId: "p1",
    threadId: null,
    state,
    lastEventSequence,
    createdAt: at,
    updatedAt: at,
  };
}

export function testEvent(sequence: number, runId = "run-1"): RunEvent {
  return {
    sequence,
    runId,
    at,
    kind: { type: "userMessage", text: `Fix the login bug (${sequence})` },
  };
}

export function testApproval(): ApprovalSummary {
  return {
    approvalId: "approval-1",
    runId: "run-1",
    state: "approved",
    action: { type: "gitPush", remote: "origin", branch: "main", commit: "abc1234" },
    expiresAt: at,
  };
}

export class MockDaemon {
  readonly token: string;
  readonly identity: MockIdentity;
  readonly requested: RecordedRequest[] = [];
  eventsMode: EventsMode = "normal";
  #server: Server | null = null;
  #runs = new Map<string, MockRun>();
  #nextRun = 1;
  #clients = new Set<{ runId: string; response: ServerResponse; closed: boolean }>();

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
    for (const client of this.#clients) {
      if (!client.closed) client.response.destroy();
    }
    this.#clients.clear();
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }

  seedRun(summary: RunSummary = testRunSummary("run-1"), events: RunEvent[] = []): RunSummary {
    const stored: MockRun = { summary, events, keys: new Map() };
    this.#runs.set(summary.runId, stored);
    return summary;
  }

  run(runId: string): { summary: RunSummary; events: RunEvent[] } | null {
    const stored = this.#runs.get(runId);
    return stored === undefined ? null : { summary: stored.summary, events: stored.events };
  }

  /// Commits one event like the service: the summary watermark moves with it
  /// and live subscribers receive the frame; a terminal state closes them with
  /// `end` after the replay.
  pushEvent(runId: string, event: RunEvent): void {
    const stored = this.#runs.get(runId);
    if (stored === undefined) return;
    stored.events.push(event);
    stored.summary = {
      ...stored.summary,
      lastEventSequence: Math.max(stored.summary.lastEventSequence, event.sequence),
      state: event.kind.type === "stateChanged" ? event.kind.to : stored.summary.state,
      updatedAt: event.at,
    };
    for (const client of this.#clients) {
      if (client.closed || client.runId !== runId) continue;
      this.#writeEvent(client.response, "run-event", event.sequence, event);
      if (stored.summary.state === "succeeded" || stored.summary.state === "failed" ||
          stored.summary.state === "stopped") {
        this.#writeEnd(client.response, stored.summary.lastEventSequence);
        client.response.end();
        client.closed = true;
      }
    }
  }

  completeRun(runId: string, state: "succeeded" | "failed" | "stopped" = "stopped"): void {
    const stored = this.#runs.get(runId);
    if (stored === undefined) return;
    const sequence = stored.summary.lastEventSequence + 1;
    this.pushEvent(runId, {
      sequence,
      runId,
      at,
      kind: { type: "stateChanged", from: stored.summary.state, to: state },
    });
  }

  eventRequestCount(): number {
    return this.requested.filter((request) => request.path.includes("/events")).length;
  }

  activeClientCount(): number {
    return [...this.#clients.values()].filter((client) => !client.closed).length;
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
        .map((stored) => ({ run: stored.summary, title: firstUserText(stored) }));
      this.#json(response, 200, { runs });
      return;
    }
    const runMatch = /^\/v3\/runs\/([^/]+)(\/[a-z]+)?$/.exec(pathname ?? "");
    if (runMatch !== null) {
      const runId = decodeURIComponent(runMatch[1] ?? "");
      const suffix = runMatch[2] ?? "";
      if (suffix === "" && request.method === "GET") {
        const stored = this.#runs.get(runId);
        if (stored === undefined) {
          this.#json(response, 404, { code: "notFound", message: "no such run" });
          return;
        }
        this.#json(response, 200, stored.summary);
        return;
      }
      if (suffix === "/events" && request.method === "GET") {
        this.#events(response, runId, request.headers["last-event-id"], query);
        return;
      }
      if (suffix === "/messages" && request.method === "POST") {
        this.#replySummary(response, runId);
        return;
      }
      if (suffix === "/stop" && request.method === "POST") {
        this.#stopRun(response, runId);
        return;
      }
    }
    const approvalMatch = /^\/v3\/approvals\/([^/]+)\/respond$/.exec(pathname ?? "");
    if (approvalMatch !== null && request.method === "POST") {
      const summary = testApproval();
      this.#json(response, 200, { ...summary, approvalId: decodeURIComponent(approvalMatch[1] ?? "") });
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

  #replySummary(response: ServerResponse, runId: string): void {
    const stored = this.#runs.get(runId);
    if (stored === undefined) {
      this.#json(response, 404, { code: "notFound", message: "no such run" });
      return;
    }
    this.#json(response, 200, stored.summary);
  }

  #stopRun(response: ServerResponse, runId: string): void {
    const stored = this.#runs.get(runId);
    if (stored === undefined) {
      this.#json(response, 404, { code: "notFound", message: "no such run" });
      return;
    }
    if (stored.summary.state !== "stopped") {
      const sequence = stored.summary.lastEventSequence + 1;
      this.pushEvent(runId, {
        sequence,
        runId,
        at,
        kind: { type: "stateChanged", from: stored.summary.state, to: "stopped" },
      });
    }
    this.#json(response, 200, stored.summary);
  }

  #events(
    response: ServerResponse,
    runId: string,
    lastEventId: IncomingHttpHeaders["last-event-id"],
    query: string,
  ): void {
    const stored = this.#runs.get(runId);
    if (stored === undefined) {
      this.#json(response, 404, { code: "notFound", message: "no such run" });
      return;
    }
    response.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
    });
    response.write(":stream-open\n\n");
    const header = typeof lastEventId === "string" ? lastEventId : undefined;
    const cursorRaw = header ?? new URLSearchParams(query).get("after") ?? undefined;
    const cursor = cursorRaw === undefined || cursorRaw === "" ? null : Number(cursorRaw);

    const client = { runId, response, closed: false };
    this.#clients.add(client);
    response.on("close", () => {
      client.closed = true;
      this.#clients.delete(client);
    });

    if (this.eventsMode === "hangOpen") return;

    const replay = cursor === null ? null : stored.events.filter((event) => event.sequence > cursor);
    if (cursor === null) {
      this.#writeEvent(response, "snapshot", stored.summary.lastEventSequence, {
        type: "snapshot",
        run: stored.summary,
        events: stored.events,
      });
    } else if (replay !== null) {
      if (this.eventsMode === "dropAfterFirst" && replay.length > 0) {
        // One replay frame, then a clean close without the terminal `end`
        // frame: the client must resume from the delivered cursor.
        const first = replay[0];
        if (first !== undefined) this.#writeEvent(response, "run-event", first.sequence, first);
        response.end();
        client.closed = true;
        return;
      }
      for (const event of replay) this.#writeEvent(response, "run-event", event.sequence, event);
    }
    const terminal = stored.summary.state === "succeeded" || stored.summary.state === "failed" ||
      stored.summary.state === "stopped";
    if (terminal) {
      this.#writeEnd(response, stored.summary.lastEventSequence);
      response.end();
      client.closed = true;
      this.#clients.delete(client);
    }
  }

  #writeEvent(response: ServerResponse, name: string, id: number, data: unknown): void {
    response.write(`event: ${name}\nid: ${id}\ndata: ${JSON.stringify(data)}\n\n`);
  }

  #writeEnd(response: ServerResponse, lastEventSequence: number): void {
    response.write(`event: end\ndata: ${JSON.stringify({ lastEventSequence })}\n\n`);
  }

  #json(response: ServerResponse, status: number, body: unknown): void {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  }
}

function firstUserText(stored: MockRun): string | null {
  const message = stored.events.find((event) => event.kind.type === "userMessage");
  if (message === undefined || message.kind.type !== "userMessage") return null;
  return message.kind.text.slice(0, 120);
}
