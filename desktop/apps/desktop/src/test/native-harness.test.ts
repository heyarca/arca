import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => {
  class Channel<T> {
    id = 1;
    onmessage: ((response: T) => void) | null = null;
    toJSON() { return `__CHANNEL__:${this.id}`; }
  }
  return { invoke: mocks.invoke, Channel };
});

import { commands } from "../bindings";
import type {
  HarnessCommandError,
  HarnessStreamFrame_Serialize,
  HarnessStreamItem_Serialize,
} from "../bindings";
import { nativeHarnessData } from "../data/harness";
import type { EventsPage, RunSummary } from "../data/harness";

const at = "2026-11-26T09:00:00Z";

function ok<T>(data: T) { return { status: "ok" as const, data }; }
// The generated commands deliver every typed error through the result envelope.
function fail(error: unknown) {
  return { status: "error" as const, error } as { status: "error"; error: HarnessCommandError };
}

function summary(state: RunSummary["state"] = "running"): RunSummary {
  return {
    runId: "run-fixture", projectId: "fixture-project", threadId: null, state,
    lastEventSequence: 0, createdAt: at, updatedAt: at,
  };
}

type SentEvent = Extract<HarnessStreamItem_Serialize, { type: "event" }>["event"];

function event(sequence: number): SentEvent {
  return { sequence, runId: "run-fixture", at, kind: { type: "userMessage", text: "Fix the login bug" } };
}

type SentFrame = HarnessStreamFrame_Serialize;
type SentSink = { onmessage: ((frame: SentFrame) => void) | null };

function eventFrame(sequence: number): SentFrame {
  return { ownerGeneration: 1, item: { type: "event", event: event(sequence) } };
}

function sentChannel(subscribe: { mock: { calls: readonly unknown[][] } }): SentSink {
  const channel = subscribe.mock.calls[0]?.[2];
  if (!channel) throw new Error("the subscribe command received no channel");
  return channel as SentSink;
}

describe("nativeHarnessData", () => {
  it("lists runs through the generated command", async () => {
    const list = vi.spyOn(commands, "harnessListRuns")
      .mockResolvedValue(ok({ runs: [{ run: summary(), title: "Fix the login bug" }] }));
    await expect(nativeHarnessData.listRuns()).resolves
      .toEqual([{ run: summary(), title: "Fix the login bug" }]);
    expect(list).toHaveBeenCalledExactlyOnceWith();
  });

  it("creates runs with the project, text and idempotency key", async () => {
    const create = vi.spyOn(commands, "harnessCreateRun").mockResolvedValue(ok(summary("accepted")));
    await expect(nativeHarnessData.createRun("fixture-project", "Ship the fix", "key-1"))
      .resolves.toMatchObject({ runId: "run-fixture", state: "accepted" });
    expect(create).toHaveBeenCalledExactlyOnceWith("fixture-project", "Ship the fix", "key-1");
  });

  it("forwards reads, follow-up messages, stops and approval responses verbatim", async () => {
    const get = vi.spyOn(commands, "harnessGetRun").mockResolvedValue(ok(summary()));
    const post = vi.spyOn(commands, "harnessPostMessage").mockResolvedValue(ok(summary()));
    const stop = vi.spyOn(commands, "harnessStopRun").mockResolvedValue(ok(summary("stopped")));
    const respond = vi.spyOn(commands, "harnessRespondApproval").mockResolvedValue(ok({
      approvalId: "approval-fixture", runId: "run-fixture", state: "approved",
      action: { type: "gitPush", remote: "origin", branch: "main", commit: "abc1234" },
      expiresAt: at,
    }));
    await nativeHarnessData.getRun("run-fixture");
    await nativeHarnessData.postMessage("run-fixture", { text: "Also update the docs", idempotencyKey: "key-2" });
    await nativeHarnessData.stopRun("run-fixture", { idempotencyKey: "key-3" });
    await nativeHarnessData.respondApproval("approval-fixture", { decision: "approve", idempotencyKey: "key-4" });
    expect(get).toHaveBeenCalledExactlyOnceWith("run-fixture");
    expect(post).toHaveBeenCalledExactlyOnceWith("run-fixture", "Also update the docs", "key-2");
    expect(stop).toHaveBeenCalledExactlyOnceWith("run-fixture", "key-3");
    expect(respond).toHaveBeenCalledExactlyOnceWith("approval-fixture", "approve", "key-4");
  });

  it("maps a stream error item to a final error page", async () => {
    const subscribe = vi.spyOn(commands, "harnessSubscribe").mockResolvedValue(ok(11));
    const unsubscribe = vi.spyOn(commands, "harnessUnsubscribe").mockResolvedValue(ok(null));
    const pages: EventsPage[] = [];
    const stop = await nativeHarnessData.subscribe("run-fixture", null, (page) => pages.push(page));
    const channel = sentChannel(subscribe);
    channel.onmessage?.({ ownerGeneration: 1, item: { type: "error", error: { kind: "transport" } } });
    channel.onmessage?.({ ownerGeneration: 2, item: { type: "error", error: { kind: "decode" } } });
    expect(pages).toEqual([{ type: "error", ownerGeneration: 1, code: "transport" }]);
    stop();
    expect(unsubscribe).not.toHaveBeenCalled();
  });

  it("forwards channel items as pages and stops after the end item", async () => {
    const subscribe = vi.spyOn(commands, "harnessSubscribe").mockResolvedValue(ok(7));
    const unsubscribe = vi.spyOn(commands, "harnessUnsubscribe").mockResolvedValue(ok(null));
    const pages: EventsPage[] = [];
    const stop = await nativeHarnessData.subscribe("run-fixture", null, (page) => pages.push(page));
    const channel = sentChannel(subscribe);
    expect(subscribe).toHaveBeenCalledExactlyOnceWith("run-fixture", null, channel);
    channel.onmessage?.(eventFrame(1));
    channel.onmessage?.({
      ownerGeneration: 1,
      item: { type: "snapshot", run: summary("stopped"), events: [event(2)] },
    });
    // Every frame is forwarded with its generation; the run view fences against the
    // current sign-in generation.
    channel.onmessage?.({ ownerGeneration: 2, item: eventFrame(3).item });
    expect(pages).toEqual([
      { type: "events", ownerGeneration: 1, events: [event(1)] },
      { type: "snapshot", ownerGeneration: 1, run: summary("stopped"), events: [event(2)] },
      { type: "events", ownerGeneration: 2, events: [event(3)] },
    ]);
    channel.onmessage?.({ ownerGeneration: 1, item: { type: "end", lastEventSequence: 2 } });
    channel.onmessage?.(eventFrame(5));
    expect(pages).toHaveLength(3);
    stop();
    expect(unsubscribe).not.toHaveBeenCalled();
  });

  it("unsubscribes through the generated command and ignores late items", async () => {
    const subscribe = vi.spyOn(commands, "harnessSubscribe").mockResolvedValue(ok(9));
    const unsubscribe = vi.spyOn(commands, "harnessUnsubscribe").mockResolvedValue(ok(null));
    const pages: EventsPage[] = [];
    const stop = await nativeHarnessData.subscribe("run-fixture", 4, (page) => pages.push(page));
    const channel = sentChannel(subscribe);
    expect(subscribe).toHaveBeenCalledExactlyOnceWith("run-fixture", 4, channel);
    stop();
    expect(unsubscribe).toHaveBeenCalledExactlyOnceWith(9);
    channel.onmessage?.(eventFrame(5));
    expect(pages).toEqual([]);
  });

  it.each([
    [fail({ kind: "harness", error: { kind: "notFound" } }), { code: "notFound", message: "" }],
    [fail({ kind: "harness", error: { kind: "idempotencyConflict" } }), { code: "idempotencyConflict", message: "" }],
    [fail({ kind: "harness", error: { kind: "unexpectedStatus", status: 500 } }), { code: "unexpectedStatus", message: "" }],
    [fail({ kind: "harnessUnavailable" }), { code: "unavailable", message: "" }],
    [fail({ kind: "harnessNotLinked" }), { code: "unauthorized", message: "" }],
    [fail({ kind: "harnessNotSetUp" }), { code: "notAvailable", message: "" }],
    [fail({ kind: "harnessUnsafeSocket" }), { code: "unsafeSocket", message: "" }],
    [fail({ kind: "harnessIdentityMismatch" }), { code: "identityMismatch", message: "" }],
    [fail({ kind: "somethingElse" }), { code: "internal", message: "" }],
  ])("maps command errors to error bodies %#", async (rejection, expected) => {
    const list = vi.spyOn(commands, "harnessListRuns").mockResolvedValue(rejection);
    await expect(nativeHarnessData.listRuns()).rejects.toEqual(expected);
    expect(list).toHaveBeenCalledTimes(1);
  });
});
