// An in-process mock of the Arca cloud endpoints the device sign-in flow uses
// (POST /api/arca/device, GET /api/arca/me). Tests decide when the cloud
// reports the device linked; no real accounts are involved.

import { createServer, type IncomingHttpHeaders, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { RecordedRequest } from "./mockDaemon";

export interface MockCloudIdentity {
  userId: string;
  organizationId: string;
  email: string;
  name?: string | null;
  plan?: string;
  stats?: { sessionCount: number; audioHours: number | null };
}

export class MockCloud {
  readonly requested: RecordedRequest[] = [];
  /// When non-null, /api/arca/me reports this identity as linked.
  linked: MockCloudIdentity | null = null;
  mintStatus = 200;
  meStatus = 200;
  #server: Server | null = null;
  #nextDevice = 1;
  #currentDeviceId = "";

  async start(): Promise<string> {
    const server = createServer((request, response) => {
      void this.#handle(request, response);
    });
    this.#server = server;
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject);
      server.listen(0, "localhost", resolve);
    });
    const { port } = server.address() as AddressInfo;
    return `http://localhost:${port}`;
  }

  async stop(): Promise<void> {
    const server = this.#server;
    if (server === null) return;
    this.#server = null;
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }

  currentToken(): string {
    return `d1.${this.#currentDeviceId}.signature-${this.#currentDeviceId}`;
  }

  async #handle(request: import("node:http").IncomingMessage, response: ServerResponse): Promise<void> {
    const path = request.url ?? "/";
    const headers: IncomingHttpHeaders = request.headers;
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    let body: unknown = null;
    const raw = Buffer.concat(chunks).toString("utf8");
    try {
      body = raw === "" ? null : JSON.parse(raw);
    } catch {
      body = raw;
    }
    this.requested.push({ method: request.method ?? "GET", path, headers, body });

    if (path === "/api/arca/device" && request.method === "POST") {
      if (this.mintStatus !== 200) {
        this.#json(response, this.mintStatus, { error: "mint refused" });
        return;
      }
      this.#currentDeviceId = `dev-${this.#nextDevice}`;
      this.#nextDevice += 1;
      this.#json(response, 200, {
        deviceId: this.#currentDeviceId,
        token: this.currentToken(),
      });
      return;
    }
    if (path === "/api/arca/me" && request.method === "GET") {
      if (this.meStatus !== 200) {
        this.#json(response, this.meStatus, { error: "me refused" });
        return;
      }
      const linked = this.linked;
      if (linked === null) {
        this.#json(response, 200, { linked: false, deviceId: this.#currentDeviceId });
        return;
      }
      this.#json(response, 200, {
        linked: true,
        deviceId: this.#currentDeviceId,
        userId: linked.userId,
        organizationId: linked.organizationId,
        email: linked.email,
        ...(linked.name ? { name: linked.name } : {}),
        plan: linked.plan ?? null,
        stats: linked.stats ?? null,
      });
      return;
    }
    this.#json(response, 404, { error: "no route" });
  }

  #json(response: ServerResponse, status: number, body: unknown): void {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  }
}
