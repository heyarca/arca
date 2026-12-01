import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { RecordingData, RecordingStatus } from "../data/recording";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity, snapshot } from "./fixtures";

const labels = catalogs.en;
function recorder() {
  const status: RecordingStatus = { phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false, generation: 1 };
  let event: ((value: RecordingStatus) => void) | undefined;
  const data: RecordingData = {
    status: vi.fn(async () => status),
    subscribe: vi.fn(async (cb) => { event = cb; return () => {}; }),
    start: vi.fn(async () => status), pause: vi.fn(async () => status), resume: vi.fn(async () => status),
    stop: vi.fn(async () => null), recover: vi.fn(async () => "synthetic"),
  };
  return { data, emit: (state: RecordingStatus) => event?.(state), status };
}

it("sends signed-out Record and its keyboard shortcut to sign-in without touching capture", async () => {
  const capture = recorder();
  render(<App data={fixtureData()} recording={capture.data} />);
  const rail = within(screen.getByRole("complementary"));
  fireEvent.click(rail.getByRole("button", { name: labels.record }));
  expect(await screen.findByRole("button", { name: labels.signIn })).toBeTruthy();
  expect(capture.data.start).not.toHaveBeenCalled();
  fireEvent.keyDown(window, { key: "n", metaKey: true, shiftKey: true });
  expect(capture.data.start).not.toHaveBeenCalled();
  // Plain ⌘N is a new chat now; it never records.
  fireEvent.keyDown(window, { key: "n", metaKey: true });
  expect(capture.data.start).not.toHaveBeenCalled();
});

it("keeps one recording subscription and safety Stop available across navigation", async () => {
  const capture = recorder();
  const data = fixtureData({ signInState: async () => snapshot({ status: "linked", identity }, { ownerGeneration: 1 }) });
  render(<App data={data} recording={capture.data} />);
  await screen.findByText(labels.emptyChats);
  await act(async () => capture.emit({ ...capture.status, phase: "recording", elapsedMs: 9000, sessionId: "synthetic" }));
  await screen.findByRole("button", { name: labels.recordStop });
  const subscriptionsBeforeNavigation = vi.mocked(capture.data.subscribe).mock.calls.length;
  const nav = within(screen.getByRole("navigation"));
  fireEvent.click(screen.getByRole("button", { name: labels.account }));
  fireEvent.click(nav.getByRole("button", { name: labels.memory }));
  fireEvent.click(within(await screen.findByRole("region", { name: labels.memoryRecentRecordings })).getByRole("button", { name: labels.memorySeeAll }));
  fireEvent.click(nav.getByRole("button", { name: labels.chat }));
  expect(capture.data.subscribe).toHaveBeenCalledTimes(subscriptionsBeforeNavigation);
  fireEvent.click(screen.getByRole("button", { name: labels.recordStop }));
  await waitFor(() => expect(capture.data.stop).toHaveBeenCalledTimes(1));
});


it("keeps the current screen and shows microphone instructions if local capture cannot start", async () => {
  const capture = recorder();
  vi.mocked(capture.data.start).mockRejectedValue({ kind: "microphoneDenied" });
  const localMeetings = {
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: async () => { throw new Error("no meetings"); },
    import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false,
  };
  render(<App data={fixtureData({ localMeetings })} recording={capture.data} />);
  fireEvent.click(within(screen.getByRole("complementary")).getByRole("button", { name: labels.record }));
  expect(await screen.findByText(labels.recordErrorMicrophoneDenied)).toBeTruthy();
  expect(screen.queryByRole("heading", { name: labels.library })).toBeNull();
  expect(localMeetings.list).not.toHaveBeenCalled();
});
