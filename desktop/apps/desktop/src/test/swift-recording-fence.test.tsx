import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useRecording } from "../data/recording";
import type { RecordingData, RecordingStatus } from "../data/recording";

it("masks the persistent sidebar immediately on owner change and rejects queued old-owner metadata", async () => {
  let deliver: ((status: RecordingStatus) => void) | undefined;
  const status: RecordingStatus = { phase: "paused", elapsedMs: 3500, sessionId: "first-owner-recording", recoverable: true, generation: 1 };
  const stop = vi.fn(async () => null);
  const data: RecordingData = {
    status: async () => status, start: async () => status, pause: async () => status, resume: async () => status, stop,
    recover: async () => "synthetic-recording",
    subscribe: async (cb) => { deliver = cb; return () => {}; },
  };
  const view = renderHook(({ generation }) => useRecording(data, generation), { initialProps: { generation: 1 } });
  await waitFor(() => expect(view.result.current.state.sessionId).toBe(status.sessionId));
  view.rerender({ generation: 2 });
  expect(view.result.current.state.sessionId).toBeNull();
  expect(view.result.current.state.recoverable).toBe(false);
  await act(async () => { deliver?.(status); });
  expect(view.result.current.state.sessionId).toBeNull();
  await act(async () => { await view.result.current.stop(); });
  expect(stop).toHaveBeenCalledTimes(1);
  await act(async () => { deliver?.({ ...status, generation: 2, phase: "idle", sessionId: null, recoverable: false }); });
  expect(view.result.current.state.phase).toBe("idle");
});

it("does not leave the new owner busy when a previous owner's command finishes late", async () => {
  let finish!: (status: RecordingStatus) => void;
  const state: RecordingStatus = { phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false, generation: 1 };
  const data: RecordingData = {
    status: async () => state, subscribe: async () => () => {},
    start: () => new Promise((resolve) => { finish = resolve; }),
    pause: async () => state, resume: async () => state, stop: async () => null, recover: async () => "synthetic",
  };
  const hook = renderHook(({ generation }) => useRecording(data, generation), { initialProps: { generation: 1 } });
  await act(async () => {});
  let command!: Promise<boolean>;
  act(() => { command = hook.result.current.start(); });
  expect(hook.result.current.busy).toBe(true);
  hook.rerender({ generation: 2 });
  expect(hook.result.current.busy).toBe(false);
  await act(async () => { finish(state); expect(await command).toBe(false); });
  expect(hook.result.current.busy).toBe(false);
});

it("still reads the native seed after a rejected event arrives before listener registration", async () => {
  let listen!: (unlisten: () => void) => void;
  let deliver!: (value: RecordingStatus) => void;
  const state: RecordingStatus = { phase: "recording", elapsedMs: 5000, sessionId: "current-owner", recoverable: false, generation: 2 };
  const status = vi.fn(async () => state);
  const data: RecordingData = {
    status, subscribe: (cb) => { deliver = cb; return new Promise((resolve) => { listen = resolve; }); },
    start: async () => state, pause: async () => state, resume: async () => state, stop: async () => null, recover: async () => "synthetic",
  };
  const hook = renderHook(() => useRecording(data, 2));
  act(() => { deliver({ ...state, generation: 1, sessionId: "previous-owner" }); });
  await act(async () => { listen(() => {}); });
  await waitFor(() => expect(hook.result.current.state.sessionId).toBe("current-owner"));
  expect(status).toHaveBeenCalledTimes(1);
});
