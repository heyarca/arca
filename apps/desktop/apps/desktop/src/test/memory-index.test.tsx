import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { MemoryData } from "../data/memory";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { fixtureData } from "./fixtures";

afterEach(() => vi.useRealTimers());

it("keeps the same index while an app that cannot count its changes reads the same thing again", async () => {
  vi.useFakeTimers();
  let ownerId = "me";
  const memoryIndex = vi.fn(async () => ({ ownerId, entries: [], promises: [], decisions: [] }));
  const memory = { ...fixtureData({ memoryIndex }), memorySequence: undefined } as unknown as MemoryData;
  const { result } = renderHook(() => useMemoryIndex(memory));
  await act(() => vi.advanceTimersByTimeAsync(10));
  const first = result.current.index;
  expect(first?.ownerId).toBe("me");
  await act(() => vi.advanceTimersByTimeAsync(7000));
  expect(memoryIndex.mock.calls.length).toBeGreaterThan(1);
  expect(result.current.index).toBe(first);
  ownerId = "someone else";
  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(result.current.index?.ownerId).toBe("someone else");
});
