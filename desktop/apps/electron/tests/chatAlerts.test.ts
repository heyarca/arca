import { expect, it, vi } from "vitest";
import { chatAlertCoordinator, readChatSignal } from "../src/chatAlerts";

it("only alerts for background visible chat, counts each event once and opens its thread", () => {
  let focused = true, enabled = true;
  const host = { enabled: () => enabled, focused: () => focused, badge: vi.fn(), show: vi.fn(), open: vi.fn(), refresh: vi.fn() };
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
