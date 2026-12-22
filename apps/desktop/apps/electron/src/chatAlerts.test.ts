// Regression tests for the chat-event pipe and the settings routes for Arca
// writing first. A message Arca starts names the main chat and its own stable
// id; ordinary events keep the 64-hex rule.

import { describe, expect, it, vi } from "vitest";
import { BRIEFING_THREAD_ID, chatAlertCoordinator, readChatSignal } from "./chatAlerts";
import { DaemonClient } from "./data/daemon";
import { electronBriefings } from "./data/electronData";
import type { BriefingState } from "../../desktop/src/data/contract";

const hex = "a".repeat(64);

describe("readChatSignal", () => {
  it("parses ordinary events for 64-hex threads only", () => {
    expect(readChatSignal(`chat-event {"kind":"finished","thread":"${hex}","id":"run-1"}`))
      .toEqual({ kind: "finished", thread: hex, id: "run-1" });
    expect(readChatSignal(`chat-event {"kind":"refresh","thread":"${hex}","id":"x"}`)?.kind).toBe("refresh");
    expect(readChatSignal(`chat-event {"kind":"finished","thread":"short","id":"run-1"}`)).toBeNull();
  });

  it("reads failed runs and approvals as their own alerts", () => {
    expect(readChatSignal(`chat-event {"kind":"failed","thread":"${hex}","id":"run-2"}`)?.kind).toBe("failed");
    expect(readChatSignal(`chat-event {"kind":"approval","thread":"${hex}","id":"req-1"}`)?.kind).toBe("approval");
    expect(readChatSignal(`chat-event {"kind":"approval","thread":"short","id":"req-1"}`)).toBeNull();
    // A past-due ask alerts like any chat event, keyed by its ask id so it never alerts twice.
    expect(readChatSignal(`chat-event {"kind":"overdue","thread":"${hex}","id":"ask-1"}`)?.kind).toBe("overdue");
    expect(readChatSignal(`chat-event {"kind":"overdue","thread":"short","id":"ask-1"}`)).toBeNull();
  });

  it("reads a message Arca started, in a chat of the app or an imported one", () => {
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"${hex}","id":"message-1","notify":true}`))
      .toEqual({ kind: "arca", thread: hex, id: "message-1", notify: true });
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"${hex}","id":"message-1","notify":false}`)?.notify).toBe(false);
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"import:claudeAgent:0e8c-1","id":"message-1"}`)?.kind).toBe("arca");
    for (const thread of ["short", BRIEFING_THREAD_ID, "import:claudeAgent:../x"])
      expect(readChatSignal(`chat-event {"kind":"arca","thread":"${thread}","id":"message-1"}`)).toBeNull();
  });

  it("accepts the briefing event only with the reserved thread id", () => {
    expect(readChatSignal(`chat-event {"kind":"briefing","thread":"${BRIEFING_THREAD_ID}","id":"cleared-1","notify":false}`))
      .toEqual({ kind: "briefing", thread: BRIEFING_THREAD_ID, id: "cleared-1", notify: false });
    expect(readChatSignal(`chat-event {"kind":"briefing","thread":"${hex}","id":"cleared-1"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"finished","thread":"${BRIEFING_THREAD_ID}","id":"run-1"}`)).toBeNull();
  });

  it("accepts the notify flag on Arca's own events only, as a boolean", () => {
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"${hex}","id":"message-2","notify":"yes"}`)).toBeNull();
    // Ordinary events never carry it.
    expect(readChatSignal(`chat-event {"kind":"finished","thread":"${hex}","id":"run-1","notify":false}`)).toBeNull();
  });

  it("parses meeting events for canonical meeting ids with an outcome", () => {
    const uuid = "0e8c4e58-8bc0-4d6e-9d36-4a8ba1d0f3aa";
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid}","id":"${uuid}:notes","outcome":"notes"}`))
      .toEqual({ kind: "meeting", thread: uuid, id: `${uuid}:notes`, outcome: "notes" });
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid.toUpperCase()}","id":"x","outcome":"notes"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${hex}","id":"x","outcome":"notes"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid}","id":"x"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid}","id":"interrupted-1","outcome":"interrupted"}`)?.outcome).toBe("interrupted");
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid}","id":"x","outcome":"finished"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"meeting","thread":"${uuid}","id":"x","outcome":"failed","notify":true}`)).toBeNull();
  });

  it("rejects malformed payloads and oversized ids", () => {
    expect(readChatSignal("listening 9323")).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"${hex}"}`)).toBeNull();
    expect(readChatSignal(`chat-event {"kind":"arca","thread":"${hex}","id":"${"x".repeat(257)}"}`)).toBeNull();
  });
});

type Host = Parameters<typeof chatAlertCoordinator>[0];

function host(overrides: Partial<Host> = {}) {
  const calls = { badge: [] as number[], show: [] as string[], open: [] as string[], openMeeting: [] as string[], refresh: [] as string[] };
  const h: Host = {
    enabled: () => true,
    focused: () => false,
    badge: (n) => calls.badge.push(n),
    show: (kind, open, meeting) => { calls.show.push(meeting ? `${kind}:${meeting}` : kind); open(); },
    open: (thread) => calls.open.push(thread),
    openMeeting: (id) => calls.openMeeting.push(id),
    refresh: (thread) => calls.refresh.push(thread),
    ...overrides,
  };
  return { h, calls };
}

describe("chatAlertCoordinator", () => {
  const signal = (id: string, notify = true) => ({ kind: "arca" as const, thread: hex, id, notify });

  it("alerts once per message Arca started, and a click opens the main chat", () => {
    const { h, calls } = host();
    const alerts = chatAlertCoordinator(h);
    alerts.receive(signal("message-1"));
    // The stable id is the dedupe key, so a repeated event never alerts twice.
    alerts.receive(signal("message-1"));
    expect(calls.refresh).toEqual([hex, hex]);
    expect(calls.show).toEqual(["arca"]);
    expect(calls.open).toEqual([hex]);
    expect(calls.badge).toEqual([1]);
  });

  it("keeps the global notification gate and the focused-window rule", () => {
    const muted = host({ enabled: () => false });
    chatAlertCoordinator(muted.h).receive(signal("message-2"));
    expect(muted.calls.show).toEqual([]);
    expect(muted.calls.badge).toEqual([]);
    expect(muted.calls.refresh).toEqual([hex]);

    const focused = host({ focused: () => true });
    chatAlertCoordinator(focused.h).receive(signal("message-3"));
    expect(focused.calls.show).toEqual([]);
    expect(focused.calls.refresh).toEqual([hex]);
  });

  it("shows a message of the quiet hours without an alert, also when it is repeated", () => {
    const { h, calls } = host();
    const alerts = chatAlertCoordinator(h);
    alerts.receive(signal("message-4", false));
    alerts.receive(signal("message-4"));
    expect(calls.refresh).toEqual([hex, hex]);
    expect(calls.show).toEqual([]);
    expect(calls.badge).toEqual([]);
  });

  it("only refreshes the old Briefings chat", () => {
    const { h, calls } = host();
    chatAlertCoordinator(h).receive({ kind: "briefing", thread: BRIEFING_THREAD_ID, id: "cleared-1" });
    expect(calls.refresh).toEqual([BRIEFING_THREAD_ID]);
    expect(calls.show).toEqual([]);
  });

  it("hands failed and approval alerts to the shell as their own kinds", () => {
    const { h, calls } = host();
    const alerts = chatAlertCoordinator(h);
    alerts.receive({ kind: "failed", thread: hex, id: "run-9" });
    alerts.receive({ kind: "approval", thread: hex, id: "req-9" });
    expect(calls.show).toEqual(["failed", "approval"]);
    expect(calls.refresh).toEqual([hex, hex]);
  });

  it("alerts a finished meeting and opens the Library item, not a chat thread", () => {
    const { h, calls } = host();
    const alerts = chatAlertCoordinator(h);
    const uuid = "0e8c4e58-8bc0-4d6e-9d36-4a8ba1d0f3aa";
    alerts.receive({ kind: "meeting", thread: uuid, id: `${uuid}:notes`, outcome: "notes" });
    expect(calls.show).toEqual(["meeting:notes"]);
    expect(calls.openMeeting).toEqual([uuid]);
    expect(calls.open).toEqual([]);
    // Meeting events never refresh a chat thread.
    expect(calls.refresh).toEqual([]);
    const failed = host({ enabled: () => false });
    chatAlertCoordinator(failed.h).receive({ kind: "meeting", thread: uuid, id: `${uuid}:failed`, outcome: "failed" });
    expect(failed.calls.show).toEqual([]);
  });

  it("alerts each new attempt, without replaying a duplicate or alerting in focus", () => {
    let focused = false;
    const { h, calls } = host({ focused: () => focused });
    const alerts = chatAlertCoordinator(h);
    const uuid = "0e8c4e58-8bc0-4d6e-9d36-4a8ba1d0f3aa";
    const emit = (id: string, outcome: string) => {
      const line = "chat-event " + JSON.stringify({ kind: "meeting", thread: uuid, id, outcome });
      alerts.receive(readChatSignal(line)!);
    };
    emit("attempt-1", "failed");
    emit("attempt-1", "failed");
    emit("attempt-2", "failed");
    emit("attempt-3", "notes");
    focused = true;
    emit("capture-1", "interrupted");
    focused = false;
    emit("capture-1", "interrupted");
    emit("capture-2", "interrupted");
    expect(calls.show).toEqual(["meeting:failed", "meeting:failed", "meeting:notes", "meeting:interrupted"]);
  });
});

const state: BriefingState = {
  revision: 3,
  settings: {
    enabled: true, language: null, timezone: "",
    morningTime: "08:00", quietStart: "22:00", quietEnd: "07:00",
    deadlineNudges: true, notifications: true, interests: "", displayName: "",
    weather: null, sources: [],
  },
  zone: "UTC",
  nextScheduledAt: null,
  silent: null,
  recent: [],
  settingsAudit: [],
  oldMessages: 0,
};

describe("briefing routes over the daemon client", () => {
  it("reads BriefingState from GET /v3/briefings", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json(state));
    const briefings = electronBriefings(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }));
    await briefings.state();
    expect(transport.mock.calls.map(([url, init]) => [String(url), init?.method]))
      .toEqual([["http://127.0.0.1:1234/v3/briefings", "GET"]]);
  });

  it("saves settings with the expected revision and reads locations explicitly", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json(state));
    const briefings = electronBriefings(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }));
    await briefings.saveSettings(3, state.settings);
    await briefings.locations("Yeouido");
    const calls = transport.mock.calls;
    expect(calls.map(([url, init]) => [String(url), init?.method])).toEqual([
      ["http://127.0.0.1:1234/v3/briefings/settings", "PUT"],
      ["http://127.0.0.1:1234/v3/briefings/locations?q=Yeouido", "GET"],
    ]);
    expect(JSON.parse(String(calls[0]?.[1]?.body))).toEqual({ expectedRevision: 3, settings: state.settings });
  });

  it("requests a manual run by commandId and clears history by revision", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json(state));
    const briefings = electronBriefings(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }));
    await briefings.run("cmd-1");
    await briefings.run("cmd-1");
    await briefings.clearHistory(3);
    const calls = transport.mock.calls;
    expect(calls.map(([url, init]) => [String(url), init?.method])).toEqual([
      ["http://127.0.0.1:1234/v3/briefings/run", "POST"],
      ["http://127.0.0.1:1234/v3/briefings/run", "POST"],
      ["http://127.0.0.1:1234/v3/briefings/history/clear", "POST"],
    ]);
    expect(JSON.parse(String(calls[0]?.[1]?.body))).toEqual({ commandId: "cmd-1" });
    expect(JSON.parse(String(calls[1]?.[1]?.body))).toEqual({ commandId: "cmd-1" });
    expect(JSON.parse(String(calls[2]?.[1]?.body))).toEqual({ expectedRevision: 3 });
  });

  it("surfaces the daemon's settings revision conflict instead of hiding it", async () => {
    const transport = vi.fn<typeof fetch>(async (_url, init) =>
      init?.method === "PUT"
        ? Response.json({ code: "briefingConflict", message: "settings revision moved" }, { status: 409 })
        : Response.json(state));
    const briefings = electronBriefings(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }));
    await expect(briefings.saveSettings(1, state.settings)).rejects.toMatchObject({ code: "briefingConflict" });
  });
});
