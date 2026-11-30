import { expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { localCapture } from "./meetings";

it("shares the idle status poll and switches cadence as soon as recording starts", async () => {
  vi.useFakeTimers();
  try {
    let recording = false;
    const request = vi.fn(async (url: RequestInfo | URL) => {
      if (String(url).endsWith("/start")) recording = true;
      return Response.json({
        phase: recording ? "recording" : "idle", elapsedMs: 0, sessionId: null, recoverable: false,
      });
    });
    const capture = localCapture(new DaemonClient({ baseUrl: "http://localhost", fetch: request }), () => 0);
    const first = vi.fn(), second = vi.fn();
    const leave = await capture.subscribe(first);
    const stop = await capture.subscribe(second);
    await vi.advanceTimersByTimeAsync(4000);
    expect(request).toHaveBeenCalledTimes(1);
    expect(first).toHaveBeenCalledOnce();
    expect(second).toHaveBeenCalledOnce();
    leave();
    await capture.start(false);
    await vi.advanceTimersByTimeAsync(800);
    expect(request).toHaveBeenCalledTimes(3);
    expect(first).toHaveBeenCalledOnce();
    expect(second).toHaveBeenCalledTimes(3);
    stop();
    await vi.advanceTimersByTimeAsync(4000);
    expect(request).toHaveBeenCalledTimes(3);
  } finally {
    vi.useRealTimers();
  }
});
