import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DaemonClient } from "./daemon";
import { electronHarnessData } from "./electronData";
import { MockDaemon, testEvent, testRunSummary } from "../test-support/mockDaemon";
import type { EventsPage, HarnessData } from "../../../desktop/src/data/harness";
import { waitFor } from "../test-support/waitFor";

describe("electronHarnessData", () => {
  let daemon: MockDaemon;
  let baseUrl: string;

  beforeEach(async () => {
    daemon = new MockDaemon();
    baseUrl = await daemon.start();
  });

  afterEach(async () => {
    await daemon.stop();
  });

  const fastDelays = [5, 5, 5, 5, 5, 5];

  const harness = (generation: () => number = () => 1): HarnessData =>
    electronHarnessData({
      client: new DaemonClient({ baseUrl, bearer: async () => daemon.token }),
      ownerGeneration: generation,
      reconnectDelaysMs: fastDelays,
    });

  it("lists runs through GET /v3/runs", async () => {
    const summary = daemon.seedRun();
    await expect(harness().listRuns()).resolves.toEqual([
      { run: summary, title: null },
    ]);
  });

  it("does not request the general run routes from a chat-only daemon", async () => {
    const { createServer } = await import("node:http");
    let requests = 0;
    const server = createServer((_request, response) => { requests++; response.writeHead(404).end(); });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const address = server.address() as { port: number };
    const client = new DaemonClient({ baseUrl: `http://127.0.0.1:${address.port}` });
    const chatOnly = electronHarnessData({ client, ownerGeneration: () => 1, chatOnly: true });
    await expect(chatOnly.listRuns()).resolves.toEqual([]);
    expect(requests).toBe(0);
    // A configured daemon that answers 404 is broken, not empty: the panel shows its retry.
    await expect(electronHarnessData({ client, ownerGeneration: () => 1 }).listRuns()).rejects.toMatchObject({ code: "notFound" });
    await new Promise((resolve) => server.close(resolve));
  });

  it("creates runs with the project, text and idempotency key", async () => {
    const created = await harness().createRun("fixture-project", "Ship the fix", "key-1");
    expect(created).toMatchObject({ runId: "run-1", state: "accepted" });
    expect(daemon.requested.at(-1)?.body).toEqual({ projectId: "fixture-project", text: "Ship the fix", idempotencyKey: "key-1" });
  });

  it("reads, follows up, stops and answers approvals on the v3 routes", async () => {
    daemon.seedRun();
    const data = harness();
    await expect(data.getRun("run-1")).resolves.toMatchObject({ runId: "run-1" });
    await data.postMessage("run-1", { text: "Also the docs", idempotencyKey: "key-2" });
    expect(daemon.requested.at(-1)?.path).toBe("/v3/runs/run-1/messages");
    await data.stopRun("run-1", { idempotencyKey: "key-3" });
    expect(daemon.requested.at(-1)?.path).toBe("/v3/runs/run-1/stop");
    expect((daemon.run("run-1")?.summary.state)).toBe("stopped");
    await expect(data.respondApproval("approval-1", { decision: "approve", idempotencyKey: "key-4" }))
      .resolves.toMatchObject({ approvalId: "approval-1", state: "approved" });
    expect(daemon.requested.at(-1)?.path).toBe("/v3/approvals/approval-1/respond");
  });

  it("surfaces command failures as error bodies", async () => {
    await expect(harness().getRun("run-missing")).rejects
      .toEqual({ code: "notFound", message: "no such run" });
    const wrongBearer = electronHarnessData({
      client: new DaemonClient({ baseUrl, bearer: async () => "wrong-secret-wrong-secret-1234" }),
      ownerGeneration: () => 1,
      reconnectDelaysMs: fastDelays,
    });
    await expect(wrongBearer.listRuns()).rejects
      .toEqual({ code: "unauthorized", message: "authentication required" });
  });

  it("delivers the initial snapshot with the owner generation and stops at end", async () => {
    const summary = testRunSummary("run-1", "succeeded", 2);
    const events = [testEvent(1), testEvent(2)];
    daemon.seedRun(summary, events);
    const pages: EventsPage[] = [];
    const stop = await harness().subscribe("run-1", null, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1);
    expect(pages[0]).toEqual({
      type: "snapshot",
      ownerGeneration: 1,
      run: summary,
      events,
    });
    await waitFor(() => daemon.activeClientCount() === 0);
    stop();
    expect(daemon.eventRequestCount()).toBe(1);
  });

  it("resumes from Last-Event-ID and forwards live events as pages", async () => {
    const summary = testRunSummary("run-1", "running", 2);
    daemon.seedRun(summary, [testEvent(1), testEvent(2)]);
    const pages: EventsPage[] = [];
    const stop = await harness().subscribe("run-1", 1, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1);
    expect(pages[0]).toEqual({ type: "events", ownerGeneration: 1, events: [testEvent(2)] });
    expect(daemon.requested.at(-1)?.headers["last-event-id"]).toBe("1");

    daemon.pushEvent("run-1", { ...testEvent(3), kind: { type: "agentMessage", text: "Working" } });
    await waitFor(() => pages.length >= 2);
    expect(pages[1]).toEqual({
      type: "events",
      ownerGeneration: 1,
      events: [{ ...testEvent(3), kind: { type: "agentMessage", text: "Working" } }],
    });

    daemon.completeRun("run-1", "stopped");
    await waitFor(() => daemon.activeClientCount() === 0);
    await waitFor(() => pages.some((page) => page.type === "events" && page.events[0]?.sequence === 4));
    const before = pages.length;
    daemon.pushEvent("run-1", testEvent(5));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(pages.length).toBe(before);
    stop();
  });

  it("tags every page with the generation read at delivery time", async () => {
    const summary = testRunSummary("run-1", "succeeded", 1);
    daemon.seedRun(summary, [testEvent(1)]);
    let generation = 3;
    const pages: EventsPage[] = [];
    const stop = await harness(() => generation).subscribe("run-1", null, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1);
    generation = 9;
    expect(pages[0]?.ownerGeneration).toBe(3);
    stop();
  });

  it("turns an HTTP refusal into one fatal error page", async () => {
    const pages: EventsPage[] = [];
    const stop = await harness().subscribe("run-missing", null, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1);
    expect(pages[0]).toEqual({ type: "error", ownerGeneration: 1, code: "notFound" });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(pages).toHaveLength(1);
    expect(daemon.eventRequestCount()).toBe(1);
    stop();
  });

  it("reconnects a dropped stream from the delivered cursor", async () => {
    daemon.eventsMode = "dropAfterFirst";
    const summary = testRunSummary("run-1", "running", 3);
    daemon.seedRun(summary, [testEvent(1), testEvent(2), testEvent(3)]);
    const pages: EventsPage[] = [];
    const stop = await harness().subscribe("run-1", 0, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1);
    daemon.eventsMode = "normal";
    await waitFor(() => pages.length >= 3, 4_000);
    expect(pages.map((page) => (page.type === "events" ? page.events[0]?.sequence : null))).toEqual([1, 2, 3]);
    await waitFor(() => daemon.eventRequestCount() >= 2);
    const requests = daemon.requested.filter((request) => request.path.includes("/events"));
    expect(requests[1]?.headers["last-event-id"]).toBe("1");
    daemon.completeRun("run-1");
    await waitFor(() => daemon.activeClientCount() === 0);
    stop();
  });

  it("ends with an unavailable error page after exhausting reconnects", async () => {
    await daemon.stop();
    const pages: EventsPage[] = [];
    const stop = await electronHarnessData({
      client: new DaemonClient({ baseUrl, bearer: async () => daemon.token }),
      ownerGeneration: () => 1,
      reconnectDelaysMs: [5, 5, 5],
    }).subscribe("run-1", null, (page) => pages.push(page));
    await waitFor(() => pages.length >= 1, 4_000);
    expect(pages).toEqual([{ type: "error", ownerGeneration: 1, code: "unavailable" }]);
    stop();
  });

  it("aborts a hanging stream on unsubscribe without delivering pages", async () => {
    daemon.eventsMode = "hangOpen";
    daemon.seedRun();
    const pages: EventsPage[] = [];
    const stop = await harness().subscribe("run-1", null, (page) => pages.push(page));
    await waitFor(() => daemon.activeClientCount() === 1);
    stop();
    await waitFor(() => daemon.activeClientCount() === 0);
    expect(pages).toEqual([]);
  });
});
