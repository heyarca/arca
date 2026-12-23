import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { RecordControl } from "../components/RecordControl";
import { useRecording } from "../data/recording";
import type { LiveRecordingStatus, RecordingStatus } from "../data/recording";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;

const mocks = vi.hoisted(() => ({
  status: vi.fn(),
  start: vi.fn(),
  pause: vi.fn(),
  resume: vi.fn(),
  stop: vi.fn(),
  recover: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => ({}) }));

vi.mock("../bindings", () => ({
  commands: {
    recordingStatus: mocks.status,
    recordingStart: mocks.start,
    recordingPause: mocks.pause,
    recordingResume: mocks.resume,
    recordingStop: mocks.stop,
    recordingRecover: mocks.recover,
  },
  events: {
    recordingStateChanged: () => ({ listen: mocks.listen }),
  },
}));

let deliver: ((event: { payload: LiveRecordingStatus }) => void) | undefined;
// The mocked listener receives the Tauri event envelope, like the real one.
const emit = (state: LiveRecordingStatus) => deliver?.({ payload: state });
const idle: RecordingStatus = { phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false, generation: 7 };
const recording = (elapsedMs = 3200): RecordingStatus => ({ phase: "recording", elapsedMs, sessionId: "session-1", recoverable: false, generation: 7 });

beforeEach(() => {
  deliver = undefined;
  mocks.status.mockReset().mockResolvedValue(idle);
  mocks.start.mockReset().mockResolvedValue(recording());
  mocks.pause.mockReset().mockResolvedValue(recording());
  mocks.resume.mockReset().mockResolvedValue(recording());
  mocks.stop.mockReset().mockResolvedValue("session-1");
  mocks.recover.mockReset().mockResolvedValue("session-1");
  mocks.listen.mockReset().mockImplementation(async (callback: typeof deliver) => {
    deliver = callback;
    return () => {};
  });
});

it("offers record when idle and starts with microphone and system audio", async () => {
  render(<RecordControl />);
  expect(await screen.findByRole("button", { name: labels.record })).toBeTruthy();
  expect(screen.getByRole("timer").textContent).toBe("0:00");
  expect(screen.getByText(labels.recordBadgeIdle)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.record }));
  await waitFor(() => expect(mocks.start).toHaveBeenCalledWith(true));
});

it("shows elapsed time and the phase badge from the native events", async () => {
  render(<RecordControl />);
  await screen.findByRole("button", { name: labels.record });
  await act(async () => emit(recording(3200)));
  expect(screen.getByRole("timer").textContent).toBe("0:03");
  expect(screen.getByText(labels.recordBadgeRecording)).toBeTruthy();
  await act(async () => emit({ ...recording(6500), phase: "paused" }));
  expect(screen.getByRole("timer").textContent).toBe("0:06");
  expect(screen.getByText(labels.recordBadgePaused)).toBeTruthy();
});

it("swaps the buttons per phase: pause and stop while recording, resume after pausing", async () => {
  render(<RecordControl />);
  await screen.findByRole("button", { name: labels.record });
  await act(async () => emit(recording()));
  expect(screen.queryByRole("button", { name: labels.record })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.recordPause }));
  await waitFor(() => expect(mocks.pause).toHaveBeenCalled());
  await act(async () => emit({ ...recording(), phase: "paused" }));
  fireEvent.click(screen.getByRole("button", { name: labels.recordResume }));
  await waitFor(() => expect(mocks.resume).toHaveBeenCalled());
  expect(screen.getByRole("button", { name: labels.recordStop })).toBeTruthy();
});

it("reports a dropped system audio tap and keeps the microphone recording", async () => {
  mocks.start.mockRejectedValueOnce({ kind: "systemAudioUnavailable" });
  render(<RecordControl />);
  fireEvent.click(await screen.findByRole("button", { name: labels.record }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toBe(labels.recordErrorSystemAudio);
  await act(async () => emit(recording(1600)));
  expect(screen.getByText(labels.recordBadgeRecording)).toBeTruthy();
});

it("maps microphone denial to the system settings guidance", async () => {
  mocks.start.mockRejectedValueOnce({ kind: "microphoneDenied" });
  render(<RecordControl />);
  fireEvent.click(await screen.findByRole("button", { name: labels.record }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.recordErrorMicrophoneDenied);
  expect(screen.queryByText(labels.recordBadgeRecording)).toBeNull();
});

it("reports a refused start without a linked sign-in", async () => {
  mocks.start.mockRejectedValueOnce({ kind: "notLinked" });
  render(<RecordControl />);
  fireEvent.click(await screen.findByRole("button", { name: labels.record }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.recordErrorNotLinked);
});

it("finishes through the stop button and offers a new recording", async () => {
  render(<RecordControl />);
  await act(async () => emit(recording(9600)));
  fireEvent.click(screen.getByRole("button", { name: labels.recordStop }));
  await waitFor(() => expect(mocks.stop).toHaveBeenCalled());
  await act(async () => emit({ ...recording(9600), phase: "finished" }));
  expect(screen.getByText(labels.recordBadgeFinished)).toBeTruthy();
  expect(await screen.findByRole("button", { name: labels.record })).toBeTruthy();
});

it("keeps warning that only the microphone is captured while the recording runs", async () => {
  render(<RecordControl />);
  await screen.findByRole("button", { name: labels.record });
  await act(async () => emit({ ...recording(), systemAudio: false }));
  expect(screen.getByText(labels.recordErrorSystemAudio)).toBeTruthy();
  await act(async () => emit({ ...recording(9600), systemAudio: true }));
  expect(screen.queryByText(labels.recordErrorSystemAudio)).toBeNull();
  // Idle has no sources to report.
  await act(async () => emit(idle));
  expect(screen.queryByText(labels.recordErrorSystemAudio)).toBeNull();
});

it("offers resume while a capture source is recovering", async () => {
  render(<RecordControl />);
  await act(async () => emit({ ...recording(6400), phase: "recovering" }));
  expect(screen.getByText(labels.recordBadgeRecovering)).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.recordResume })).toBeTruthy();
});

it("offers an explicit recover action while a session is recoverable", async () => {
  render(<RecordControl />);
  await act(async () => emit({ ...idle, recoverable: true }));
  fireEvent.click(await screen.findByRole("button", { name: labels.recordRecover }));
  await waitFor(() => expect(mocks.recover).toHaveBeenCalled());
  await act(async () => emit(idle));
  expect(screen.queryByRole("button", { name: labels.recordRecover })).toBeNull();
});

it("ignores payloads and seed reads from an older generation", async () => {
  render(<RecordControl />);
  // The newest generation fences delivery: a stale payload cannot rewind
  // the visible state.
  await act(async () => emit({ ...recording(3200), generation: 10 }));
  expect(screen.getByRole("timer").textContent).toBe("0:03");
  await act(async () => emit({ ...recording(), generation: 9 }));
  expect(screen.getByRole("timer").textContent).toBe("0:03");
  expect(screen.getByText(labels.recordBadgeRecording)).toBeTruthy();
  // A newer generation is adopted, and an older one after it is dropped.
  await act(async () => emit({ ...idle, generation: 11 }));
  expect(screen.getByRole("button", { name: labels.record })).toBeTruthy();
  expect(screen.getByRole("timer").textContent).toBe("0:00");
  await act(async () => emit({ ...recording(), generation: 10 }));
  expect(screen.getByRole("button", { name: labels.record })).toBeTruthy();
  expect(screen.getByRole("timer").textContent).toBe("0:00");
});

it("keeps the recover action for every session without remounting", async () => {
  render(<RecordControl />);
  await act(async () => emit({ ...idle, recoverable: true }));
  fireEvent.click(await screen.findByRole("button", { name: labels.recordRecover }));
  await waitFor(() => expect(mocks.recover).toHaveBeenCalledTimes(1));
  // The first recovery finishes; another session is still recoverable, so
  // the same mounted control offers recovery again.
  await act(async () => emit({ ...idle, recoverable: true }));
  fireEvent.click(screen.getByRole("button", { name: labels.recordRecover }));
  await waitFor(() => expect(mocks.recover).toHaveBeenCalledTimes(2));
  // The second recovery finishes and the action goes away.
  await act(async () => emit({ ...idle, recoverable: false }));
  expect(screen.queryByRole("button", { name: labels.recordRecover })).toBeNull();
});

it.each([
  ["microphoneMissing", labels.recordErrorMicrophoneMissing],
  ["microphoneBusy", labels.recordErrorMicrophoneBusy],
  ["startFailed", labels.recordErrorStartFailed],
])("explains %s in its own words, and forgets it once something records", async (kind, message) => {
  mocks.start.mockRejectedValueOnce({ kind });
  render(<RecordControl />);
  fireEvent.click(await screen.findByRole("button", { name: labels.record }));
  expect((await screen.findByRole("alert")).textContent).toBe(message);
  // The notch, for example, got it to work in the meantime. It does not come back when that recording ends.
  await act(async () => emit(recording()));
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => emit(idle));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("lets the person take back a start that has no answer yet", async () => {
  let answer!: (result: { status: "ok"; data: RecordingStatus }) => void;
  mocks.start.mockReturnValueOnce(new Promise((resolve) => { answer = resolve; }));
  mocks.stop.mockResolvedValueOnce({ status: "ok", data: null });
  const finished = vi.fn<(records: boolean) => void>();
  const { result } = renderHook(() => useRecording());
  const view = render(<RecordControl variant="sidebar" controller={result.current} />);
  await act(async () => {});
  act(() => { void result.current.start().then(finished); });
  await act(async () => emit({ ...idle, phase: "starting" }));
  expect(result.current.busy).toBe(true);
  view.rerender(<RecordControl variant="sidebar" controller={result.current} />);
  expect(screen.getByText(labels.recordBadgeStarting)).toBeTruthy();
  const cancel = screen.getByRole("button", { name: labels.recordCancel }) as HTMLButtonElement;
  expect(cancel.disabled).toBe(false);
  await act(async () => { fireEvent.click(cancel); });
  expect(mocks.stop).toHaveBeenCalledOnce();
  await act(async () => { emit(idle); answer({ status: "ok", data: idle }); });
  view.rerender(<RecordControl variant="sidebar" controller={result.current} />);
  expect(finished).toHaveBeenCalledWith(false);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("button", { name: labels.record })).toBeTruthy();
});

it.each(["panel", "sidebar"] as const)("says that the microphone has no sound before it says that it is alone (%s)", async (variant) => {
  render(<RecordControl variant={variant} />);
  await screen.findByRole("button", { name: labels.record });
  const hints = () => screen.queryAllByRole("status").map((hint) => hint.textContent);
  await act(async () => emit({ ...recording(), systemAudio: true, microphoneSilent: true }));
  expect(hints()).toEqual([labels.recordMicrophoneSilent]);
  await act(async () => emit({ ...recording(), systemAudio: false, microphoneSilent: true }));
  expect(hints()).toEqual([labels.recordMicrophoneSilent, labels.recordErrorSystemAudio]);
  // The first sound takes it back, also when nothing else in the status changed.
  await act(async () => emit({ ...recording(), systemAudio: false, microphoneSilent: false }));
  expect(hints()).toEqual([labels.recordErrorSystemAudio]);
  await act(async () => emit(idle));
  expect(hints()).toEqual([]);
});
