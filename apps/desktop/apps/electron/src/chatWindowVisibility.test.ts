import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { watchChatWindowVisibility } from "./chatWindowVisibility";

describe("chat window visibility", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("reports a silent hide and restore without repeating acknowledged states", async () => {
    let visible = true;
    const send = vi.fn<(visible: boolean) => Promise<void>>(async () => {});
    const watcher = watchChatWindowVisibility(() => visible, send, vi.fn());
    await vi.advanceTimersByTimeAsync(10_000);
    expect(send.mock.calls).toEqual([[true]]);

    visible = false;
    await vi.advanceTimersByTimeAsync(5_000);
    expect(send.mock.calls).toEqual([[true], [false]]);

    visible = true;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(send.mock.calls).toEqual([[true], [false], [true]]);

    watcher.stop();
    visible = false;
    await vi.advanceTimersByTimeAsync(5_000);
    expect(send).toHaveBeenCalledTimes(3);
  });

  it("resends the current visibility after an ambiguous failure", async () => {
    const error = new Error("response lost");
    const send = vi.fn<(visible: boolean) => Promise<void>>(async () => {}).mockRejectedValueOnce(error);
    const onError = vi.fn();
    const watcher = watchChatWindowVisibility(() => true, send, onError);
    await vi.advanceTimersByTimeAsync(0);
    expect(onError).toHaveBeenCalledWith(error);

    await vi.advanceTimersByTimeAsync(5_000);
    expect(send.mock.calls).toEqual([[true], [true]]);
    watcher.stop();
  });

  it("reports only the first error until a send succeeds", async () => {
    let visible = true;
    const error = new Error("daemon unreachable");
    const send = vi.fn<(visible: boolean) => Promise<void>>(async () => {})
      .mockRejectedValueOnce(error)
      .mockRejectedValueOnce(error);
    const onError = vi.fn();
    const watcher = watchChatWindowVisibility(() => visible, send, onError);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(send.mock.calls).toEqual([[true], [true], [true]]);
    expect(onError.mock.calls).toEqual([[error]]);

    visible = false;
    const nextError = new Error("daemon disconnected again");
    send.mockRejectedValueOnce(nextError);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(onError.mock.calls).toEqual([[error], [nextError]]);
    watcher.stop();
  });
});
