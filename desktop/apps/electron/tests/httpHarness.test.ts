// The HTTP HarnessData implementation against a mock v3 server: route and
// request-body shapes, ErrorBody mapping, and the SSE run-stream frames the
// daemon emits.

import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { EventsPage } from "@arca/desktop/src/data/harness";
import { httpHarnessData } from "../src/renderer/httpHarness";

type Handler = (request: IncomingMessage, response: ServerResponse, body: string) => void;

const servers: Server[] = [];

beforeEach(() => {
  servers.length = 0;
});

function mockHarnessServer(handler: Handler): Promise<string> {
  const server = createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk: Buffer) => chunks.push(chunk));
    request.on("end", () => handler(request, response, Buffer.concat(chunks).toString("utf8")));
  });
  servers.push(server);
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      resolve(`http://127.0.0.1:${(server.address() as { port: number }).port}`);
    });
  });
}

afterEach(async () => {
  await Promise.all(
    servers.map(
      (server) => new Promise<void>((resolve) => server.close(() => resolve())),
    ),
  );
});

function sseResponse(response: ServerResponse, frames: string): void {
  response.writeHead(200, { "content-type": "text/event-stream" });
  response.end(frames);
}

describe("httpHarnessData", () => {
  it("lists runs and keeps the title rows", async () => {
    const baseUrl = await mockHarnessServer((request, response) => {
      expect(request.method).toBe("GET");
      expect(request.url).toBe("/v3/runs");
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify({
          runs: [
            { run: { runId: "r-1", projectId: "p-1", state: "running", lastEventSequence: 2, createdAt: "t0", updatedAt: "t1" }, title: "first user message" },
          ],
        }),
      );
    });
    const harness = httpHarnessData({ baseUrl });
    const runs = await harness.listRuns();
    expect(runs).toHaveLength(1);
    expect(runs[0]!.title).toBe("first user message");
    expect(runs[0]!.run.runId).toBe("r-1");
  });

  it("creates a run with the daemon's request shape", async () => {
    let seenBody = "";
    let seenContentType = "";
    const baseUrl = await mockHarnessServer((request, response, body) => {
      seenBody = body;
      seenContentType = String(request.headers["content-type"]);
      response.writeHead(201, { "content-type": "application/json" });
      response.end(JSON.stringify({ runId: "r-9", projectId: "p-1", state: "accepted", lastEventSequence: 0, createdAt: "t0", updatedAt: "t0" }));
    });
    const harness = httpHarnessData({ baseUrl });
    const summary = await harness.createRun("p-1", "do the thing", "idem-1");
    expect(summary.runId).toBe("r-9");
    expect(seenContentType).toContain("application/json");
    expect(JSON.parse(seenBody)).toEqual({ projectId: "p-1", text: "do the thing", idempotencyKey: "idem-1" });
  });

  it("throws the daemon's ErrorBody on failures", async () => {
    const baseUrl = await mockHarnessServer((_request, response) => {
      response.writeHead(404, { "content-type": "application/json" });
      response.end(JSON.stringify({ code: "notFound", message: "no route for this path" }));
    });
    const harness = httpHarnessData({ baseUrl });
    await expect(harness.getRun("missing")).rejects.toEqual({ code: "notFound", message: "no route for this path" });
  });

  it("maps a dead endpoint to unavailable", async () => {
    const harness = httpHarnessData({ baseUrl: "http://127.0.0.1:1" });
    await expect(harness.listRuns()).rejects.toEqual({ code: "unavailable", message: "" });
  });

  it("posts messages, stops, and answers approvals on the v3 routes", async () => {
    const seen: string[] = [];
    const summary = JSON.stringify({ runId: "r-1", projectId: "p-1", state: "stopped", lastEventSequence: 7, createdAt: "t0", updatedAt: "t9" });
    const baseUrl = await mockHarnessServer((request, response, body) => {
      seen.push(`${request.method} ${request.url} ${body}`);
      response.writeHead(200, { "content-type": "application/json" });
      if (request.url === "/v3/runs/r-1/messages") response.end(summary);
      else if (request.url === "/v3/runs/r-1/stop") response.end(summary);
      else if (request.url === "/v3/approvals/a-1/respond") {
        response.end(
          JSON.stringify({ approvalId: "a-1", runId: "r-1", state: "rejected", action: { type: "gitPush", remote: "origin", branch: "b", commit: "c" }, expiresAt: "t0" }),
        );
      } else {
        response.writeHead(404);
        response.end(JSON.stringify({ code: "notFound", message: "" }));
      }
    });
    const harness = httpHarnessData({ baseUrl });
    await harness.postMessage("r-1", { text: "go", idempotencyKey: "k1" });
    await harness.stopRun("r-1", { idempotencyKey: "k2" });
    const approval = await harness.respondApproval("a-1", { decision: "reject", idempotencyKey: "k3" });
    expect(approval.state).toBe("rejected");
    expect(seen).toEqual([
      'POST /v3/runs/r-1/messages {"text":"go","idempotencyKey":"k1"}',
      'POST /v3/runs/r-1/stop {"idempotencyKey":"k2"}',
      'POST /v3/approvals/a-1/respond {"decision":"reject","idempotencyKey":"k3"}',
    ]);
  });

  it("maps SSE frames onto EventsPages and closes on end", async () => {
    const snapshot = { type: "snapshot", run: { runId: "r-1", projectId: "p-1", state: "running", lastEventSequence: 2, createdAt: "t0", updatedAt: "t2" }, events: [{ sequence: 1, runId: "r-1", at: "t1", kind: { type: "stateChanged", from: "accepted", to: "running" } }, { sequence: 2, runId: "r-1", at: "t2", kind: { type: "agentMessage", text: "working" } }] };
    const event = { sequence: 3, runId: "r-1", at: "t3", kind: { type: "workflowStep", step: "edit", status: "running" } };
    const frames = [
      `event: snapshot\nid: 2\ndata: ${JSON.stringify(snapshot)}\n\n`,
      ": keep-alive\n\n",
      `event: run-event\nid: 3\ndata: ${JSON.stringify(event)}\n\n`,
      "event: end\ndata: {\"lastEventSequence\":3}\n\n",
    ].join("");
    const baseUrl = await mockHarnessServer((_request, response) => sseResponse(response, frames));
    const harness = httpHarnessData({ baseUrl });

    const pages: EventsPage[] = [];
    const unsubscribe = await harness.subscribe("r-1", null, (page) => pages.push(page));
    await new Promise((resolve) => setTimeout(resolve, 120));
    unsubscribe();

    expect(pages).toHaveLength(2);
    expect(pages[0]).toEqual(snapshot);
    expect(pages[1]).toEqual({ type: "events", events: [event] });
  });

  it("surfaces a dropped stream as unavailable", async () => {
    const baseUrl = await mockHarnessServer((_request, response) => {
      response.writeHead(200, { "content-type": "text/event-stream" });
      response.write("event: snapshot\ndata: {\"type\":\"snapshot\",\"run\":{\"runId\":\"r-1\"},\"events\":[]}\n\n");
      setTimeout(() => response.destroy(), 60);
    });
    const harness = httpHarnessData({ baseUrl });

    const pages: EventsPage[] = [];
    const unsubscribe = await harness.subscribe("r-1", null, (page) => pages.push(page));
    await new Promise((resolve) => setTimeout(resolve, 300));
    unsubscribe();

    const last = pages.at(-1);
    expect(last?.type).toBe("error");
    if (last?.type === "error") expect(last.code).toBe("unavailable");
  });

  it("does not dispatch an error after the caller unsubscribes", async () => {
    const baseUrl = await mockHarnessServer((_request, response) => {
      // The stream never ends; the caller hangs up first.
      response.writeHead(200, { "content-type": "text/event-stream" });
    });
    const harness = httpHarnessData({ baseUrl });

    const pages: EventsPage[] = [];
    const unsubscribe = await harness.subscribe("r-1", null, (page) => pages.push(page));
    unsubscribe();
    await new Promise((resolve) => setTimeout(resolve, 120));

    expect(pages).toEqual([]);
  });

  it("reports the daemon's code when the events route rejects", async () => {
    const baseUrl = await mockHarnessServer((_request, response) => {
      response.writeHead(404, { "content-type": "application/json" });
      response.end(JSON.stringify({ code: "notFound", message: "no route for this path" }));
    });
    const harness = httpHarnessData({ baseUrl });

    const pages: EventsPage[] = [];
    const unsubscribe = await harness.subscribe("missing", null, (page) => pages.push(page));
    await new Promise((resolve) => setTimeout(resolve, 120));
    unsubscribe();

    const last = pages.at(-1);
    expect(last?.type).toBe("error");
    if (last?.type === "error") expect(last.code).toBe("notFound");
  });

  it("sends Last-Event-ID on resume", async () => {
    let seenLastEventId = "";
    const baseUrl = await mockHarnessServer((request, response) => {
      seenLastEventId = String(request.headers["last-event-id"] ?? "");
      sseResponse(response, "event: end\ndata: {\"lastEventSequence\":9}\n\n");
    });
    const harness = httpHarnessData({ baseUrl });

    const unsubscribe = await harness.subscribe("r-1", 4, () => {});
    await new Promise((resolve) => setTimeout(resolve, 120));
    unsubscribe();

    expect(seenLastEventId).toBe("4");
  });
});
