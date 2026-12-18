import { expect, it, vi } from "vitest";
import { pollWhileVisible } from "../data/visiblePolling";

it("stops scheduling while minimized and refreshes on return", () => {
  vi.useFakeTimers();
  const visibility = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  const refresh = vi.fn();
  const stop = pollWhileVisible(refresh, 1000);
  expect(refresh).toHaveBeenCalledTimes(1);
  visibility.mockReturnValue(true);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(vi.getTimerCount()).toBe(0);
  vi.advanceTimersByTime(60000);
  expect(refresh).toHaveBeenCalledTimes(1);
  visibility.mockReturnValue(false);
  document.dispatchEvent(new Event("visibilitychange"));
  vi.advanceTimersByTime(1000);
  expect(refresh).toHaveBeenCalledTimes(3);
  stop();
  document.dispatchEvent(new Event("visibilitychange"));
  expect(vi.getTimerCount()).toBe(0);
  expect(refresh).toHaveBeenCalledTimes(3);
});
