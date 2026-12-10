import { expect, it, vi } from "vitest";
import { chatAlertCoordinator, readChatSignal } from "../src/chatAlerts";

it("only alerts for background visible chat, counts each event once and opens its thread", () => {
  let focused = true, enabled = true;
  const host = { enabled: () => enabled, focused: () => focused, badge: vi.fn(), show: vi.fn(), open: vi.fn(), openMeeting: vi.fn(), refresh: vi.fn() };
  const coordinator = chatAlertCoordinator(host);
  const thread = "a".repeat(64);
  const receive = (kind: string, id: string) => {
    const event = readChatSignal("chat-event " + JSON.stringify({ kind, id, thread }));
    if (event) coordinator.receive(event);
  };
  receive("finished", "focused");
  focused = false;
  receive("memory", "hidden");
  receive("talk", "voice");
  receive("refresh", "live");
  enabled = false;
  receive("finished", "disabled");
  expect(host.show).not.toHaveBeenCalled();
  expect(host.badge).not.toHaveBeenCalled();
  enabled = true;
  receive("question", "r"); receive("question", "r"); receive("finished", "done");
  expect(host.badge.mock.calls).toEqual([[1], [2]]);
  expect(host.show.mock.calls.map(([kind]) => kind)).toEqual(["question", "finished"]);
  host.show.mock.calls[0]![1]();
  expect(host.open).toHaveBeenCalledWith(thread);
  coordinator.clear();
  expect(host.badge).toHaveBeenLastCalledWith(0);
});

it("alerts a background meeting outcome once and opens the Library item", () => {
  const host = { enabled: () => true, focused: () => false, badge: vi.fn(), show: vi.fn(), open: vi.fn(), openMeeting: vi.fn(), refresh: vi.fn() };
  const coordinator = chatAlertCoordinator(host);
  const meeting = "0e8c4e58-8bc0-4d6e-9d36-4a8ba1d0f3aa";
  const receive = (outcome: string) => {
    const event = readChatSignal("chat-event " + JSON.stringify({ kind: "meeting", id: meeting + ":" + outcome, thread: meeting, outcome }));
    if (event) coordinator.receive(event);
  };
  receive("notes");
  receive("notes");
  expect(host.show).toHaveBeenCalledTimes(1);
  expect(host.show.mock.calls[0]![2]).toBe("notes");
  host.show.mock.calls[0]![1]();
  expect(host.openMeeting).toHaveBeenCalledWith(meeting);
  expect(host.open).not.toHaveBeenCalled();
  expect(host.refresh).not.toHaveBeenCalled();
  // Malformed meeting events never alert: no id outcome, wrong thread shape, or a notify flag.
  const refused = readChatSignal("chat-event " + JSON.stringify({ kind: "meeting", id: "x", thread: meeting }));
  const wrongThread = readChatSignal("chat-event " + JSON.stringify({ kind: "meeting", id: "x", thread: "a".repeat(64), outcome: "failed" }));
  const flagged = readChatSignal("chat-event " + JSON.stringify({ kind: "meeting", id: "x", thread: meeting, outcome: "failed", notify: true }));
  expect(refused).toBeNull();
  expect(wrongThread).toBeNull();
  expect(flagged).toBeNull();
});
