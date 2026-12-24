import { fixtureData } from "./fixtures";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalDetail, LocalIndex, LocalMeetings, MeetingRow } from "../data/localMeetings";
import type { LiveRecordingStatus, RecordingController } from "../data/recording";
import { MeetingDraftEditor } from "../components/MeetingDraft";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const liveText = { active: true, lines: [{ channel: "mic", startMs: 0, endMs: 12000, text: "Synthetic spoken line" }],
  provisional: [{ channel: "system", startMs: 12000, endMs: 15500, text: "Still hearing this" }] };
const liveStatus = (fields: Partial<LiveRecordingStatus> = {}): LiveRecordingStatus =>
  ({ phase: "recording", elapsedMs: 65000, sessionId: "capture-1", recoverable: false, generation: 1, live: liveText, ...fields });

function controlFake(state: LiveRecordingStatus): RecordingController {
  return {
    state, issue: null, busy: false, isCurrent: true,
    start: vi.fn(async () => true), pause: vi.fn(async () => {}), resume: vi.fn(async () => {}),
    stop: vi.fn(async () => {}), stopPrivate: vi.fn(async () => {}), recover: vi.fn(async () => {}),
  };
}

function draftFake(text = "") {
  const saved = { text, includeInNotes: false, updatedAt: null as number | null };
  return {
    read: vi.fn<NonNullable<LocalMeetings["draft"]>["read"]>(async () => saved),
    save: vi.fn<NonNullable<LocalMeetings["draft"]>["save"]>(async () => saved),
  };
}

function apiWith(rows: MeetingRow[], overrides: Partial<LocalMeetings> = {}): LocalMeetings {
  return {
    list: vi.fn(async () => ({ meetings: rows, promises: [] } satisfies LocalIndex)),
    detail: vi.fn(),
    import: vi.fn(),
    retry: vi.fn(),
    automatic: vi.fn(),
    setAutomatic: vi.fn(),
    ...overrides,
  };
}

const savedDetail = (row: MeetingRow, phase: MeetingRow["phase"], notes: LocalDetail["meeting"]["notes"]): LocalDetail => ({
  downloaded: 0, total: 0,
  meeting: { ...row, phase, durationMs: 0, transcriptionMs: 0, notesMs: 0, error: null, segments: [], notes },
});

function library(overrides: Partial<Parameters<typeof LocalLibrary>[0]> & { api: LocalMeetings; recording?: LiveRecordingStatus }) {
  const { api, recording, ...rest } = overrides;
  const props = { data: fixtureData(), api, chrome: null, query: "", recording, recordingControl: recording ? controlFake(recording) : undefined, ...rest };
  return { props, view: render(<LocalLibrary {...props} />) };
}

it("stops the active capture with per-recording exclusion only on the explicit private action", async () => {
  const recording = liveStatus();
  const control = controlFake(recording);
  const api = apiWith([], { scribe: vi.fn(async () => ({ scope: "fixture", automatic: true })) });
  library({ api, recording, recordingControl: control });
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  await act(async () => fireEvent.click(screen.getByRole("button", { name: labels.meetingScribeStopLocal })));
  expect(control.stopPrivate).toHaveBeenCalledOnce();
  expect(control.stop).not.toHaveBeenCalled();
});

it("warns that only the microphone is captured while the recording runs", async () => {
  const api = apiWith([]);
  const { props, view } = library({ api, recording: liveStatus({ systemAudio: false }) });
  expect(await screen.findByText(labels.libraryUiMicOnly)).toBeTruthy();
  expect(screen.getByText(labels.libraryUiRecordingNow)).toBeTruthy();
  // The real source state also survives reopening: the status still carries it.
  view.rerender(<LocalLibrary {...props} recording={liveStatus({ systemAudio: false, elapsedMs: 95000 })} />);
  expect(screen.getByText(labels.libraryUiMicOnly)).toBeTruthy();
  fireEvent.click(screen.getByText(labels.libraryUiRecordingNow));
  expect(screen.getByText(labels.recordErrorSystemAudio)).toBeTruthy();
  view.rerender(<LocalLibrary {...props} recording={liveStatus({ systemAudio: true })} />);
  expect(screen.queryByText(labels.libraryUiMicOnly)).toBeNull();
  expect(screen.queryByText(labels.recordErrorSystemAudio)).toBeNull();
});

it("says that the microphone has no sound first, on the card and on the live page", async () => {
  const api = apiWith([]);
  const { props, view } = library({ api, recording: liveStatus({ systemAudio: false, microphoneSilent: true }) });
  const card = await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) });
  fireEvent.click(card);
  const hints = (place: HTMLElement) => within(place).queryAllByRole("status").map((hint) => hint.textContent);
  expect(hints(card.parentElement!)).toEqual([labels.recordMicrophoneSilent, labels.libraryUiMicOnly]);
  expect(hints(screen.getByRole("article"))).toEqual([labels.recordMicrophoneSilent, labels.recordErrorSystemAudio]);
  view.rerender(<LocalLibrary {...props} recording={liveStatus({ systemAudio: true, microphoneSilent: false })} />);
  expect(screen.queryAllByRole("status")).toEqual([]);
});

it("shows live text with provisional wording apart from the final lines", async () => {
  const api = apiWith([]);
  library({ api, recording: liveStatus() });
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  const stage = await screen.findByRole("article");
  const final = stage.querySelector(".meeting-live-line");
  expect(final?.textContent).toContain("Synthetic spoken line");
  expect(final?.textContent).not.toContain("Still hearing this");
  const provisional = stage.querySelector(".meeting-live-provisional");
  expect(within(provisional as HTMLElement).getByText("Still hearing this")).toBeTruthy();
  expect(provisional?.textContent).toContain(labels.libraryUiProvisional);
  expect(stage.querySelector(".meeting-live-line")?.textContent).not.toContain(labels.libraryUiProvisional);
});

it("says live text is off when no recognizer can run instead of promising text", async () => {
  const api = apiWith([]);
  library({ api, recording: liveStatus({ live: { active: false, unavailable: true, lines: [], provisional: [] } }) });
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  const stage = await screen.findByRole("article");
  expect(within(stage).getByText(labels.libraryUiLiveUnavailable)).toBeTruthy();
  expect(within(stage).queryByText(labels.libraryUiLiveWaiting)).toBeNull();
  expect(within(stage).queryByText(labels.libraryUiLiveIdle)).toBeNull();
});

it("returns to the same live capture after opening an earlier meeting", async () => {
  const row: MeetingRow = { id: "earlier-meeting", title: "Earlier meeting", tldr: "", phase: "complete", createdAt: 0, provider: null, model: null };
  const api = apiWith([row]);
  api.detail = vi.fn(async () => savedDetail(row, "complete", { title: row.title ?? row.id, tldr: "", topics: [], decisions: [], promises: [] }));
  library({ api, recording: liveStatus() });
  expect(await screen.findByRole("heading", { name: "Earlier meeting" })).toBeTruthy();
  const card = () => screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) });
  fireEvent.click(card());
  expect(await screen.findByText("Synthetic spoken line")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.memoryBack }));
  expect(await screen.findByRole("heading", { name: "Earlier meeting" })).toBeTruthy();
  // Same active capture, still pinned while a saved meeting is open.
  fireEvent.click(card());
  expect(await screen.findByText("Synthetic spoken line")).toBeTruthy();
});

it("leaves no live text behind once the recording stops", async () => {
  const api = apiWith([]);
  const { props, view } = library({ api, recording: liveStatus() });
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  expect(await screen.findByText("Synthetic spoken line")).toBeTruthy();
  view.rerender(<LocalLibrary {...props} recording={liveStatus({ phase: "finished", live: null })} />);
  expect(screen.queryByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) })).toBeNull();
  expect(screen.queryByText("Synthetic spoken line")).toBeNull();
  expect(screen.queryByText("Still hearing this")).toBeNull();
});

it("keeps the live page while the microphone is opened again and while the recording is being saved", async () => {
  const api = apiWith([]);
  const { props, view } = library({ api, recording: liveStatus() });
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  const show = (phase: LiveRecordingStatus["phase"]) => {
    const recording = liveStatus({ phase });
    view.rerender(<LocalLibrary {...props} recording={recording} recordingControl={controlFake(recording)} />);
    return within(screen.getByRole("article"));
  };
  let stage = show("recovering");
  expect(stage.getByText(new RegExp(labels.recordBadgeRecovering))).toBeTruthy();
  expect(stage.getByRole("button", { name: labels.recordResume })).toBeTruthy();
  stage = show("stopping");
  expect(stage.getByText(new RegExp(labels.recordBadgeStopping))).toBeTruthy();
  expect((stage.getByRole("button", { name: labels.recordStop }) as HTMLButtonElement).disabled).toBe(true);
  // The meeting does not exist before it is saved, so nothing may ask for it yet.
  expect(api.detail).not.toHaveBeenCalled();
});

it("opens the stopped meeting where its live page was", async () => {
  const row: MeetingRow = { id: "earlier-meeting", title: "Earlier meeting", tldr: "", phase: "complete", createdAt: 0, provider: null, model: null };
  const stopped: MeetingRow = { ...row, id: "capture-1", title: null, phase: "transcribing" };
  const api = apiWith([row]);
  api.detail = vi.fn(async (id: string) => {
    const meeting = id === stopped.id ? stopped : row;
    return savedDetail(meeting, meeting.phase, null);
  });
  const { props, view } = library({ api, recording: liveStatus() });
  expect(await screen.findByRole("heading", { name: "Earlier meeting" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
  expect(await screen.findByText("Synthetic spoken line")).toBeTruthy();
  view.rerender(<LocalLibrary {...props} recording={liveStatus({ phase: "finished", sessionId: null, live: null })} />);
  await vi.waitFor(() => expect(api.detail).toHaveBeenLastCalledWith("capture-1"));
  expect(await screen.findByText(labels.meetingTranscribing)).toBeTruthy();
  expect(screen.queryByText(labels.libraryUiNoMatch)).toBeNull();
});

it("saves the rough draft to this capture before the stop goes out", async () => {
  vi.useFakeTimers();
  try {
    const draft = draftFake();
    const api = apiWith([], { draft });
    const control = controlFake(liveStatus());
    const order: string[] = [];
    render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" recording={liveStatus()} recordingControl={control} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
    const box = screen.getByRole("textbox", { name: labels.meetingDraftTitle }) as HTMLTextAreaElement;
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    fireEvent.change(box, { target: { value: "hold this thought" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(300); });
    expect(draft.save).toHaveBeenCalledWith("capture-1", "hold this thought", false);
    draft.save.mockClear();
    draft.save.mockImplementation(async () => { order.push("save"); return { text: "", includeInNotes: false, updatedAt: 1 }; });
    control.stop = vi.fn(async () => { order.push("stop"); });
    // Typed text the debounce has not flushed yet still beats the stop.
    fireEvent.change(box, { target: { value: "hold this thought too" } });
    fireEvent.click(screen.getByRole("button", { name: labels.recordStop }));
    for (let i = 0; i < 20 && order.length < 2; i += 1) await act(async () => { await vi.advanceTimersByTimeAsync(50); });
    expect(order).toEqual(["save", "stop"]);
    expect(draft.save).toHaveBeenLastCalledWith("capture-1", "hold this thought too", false);
  } finally { vi.useRealTimers(); }
});

it("sends one stop while the draft is still saving", async () => {
  vi.useFakeTimers();
  try {
    let release!: () => void;
    const draft = draftFake();
    draft.save.mockImplementation(() => new Promise((resolve) => { release = () => resolve({ text: "", includeInNotes: false, updatedAt: 1 }); }));
    const control = controlFake(liveStatus());
    render(<LocalLibrary data={fixtureData()} api={apiWith([], { draft })} chrome={null} query="" recording={liveStatus()} recordingControl={control} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    fireEvent.change(screen.getByRole("textbox", { name: labels.meetingDraftTitle }), { target: { value: "note" } });
    const stop = screen.getByRole("button", { name: labels.recordStop }) as HTMLButtonElement;
    fireEvent.click(stop);
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(stop.disabled).toBe(true);
    fireEvent.click(stop);
    await act(async () => { release(); await vi.advanceTimersByTimeAsync(10); });
    expect(control.stop).toHaveBeenCalledTimes(1);
  } finally { vi.useRealTimers(); }
});

it("never carries a draft from one capture to the next", async () => {
  vi.useFakeTimers();
  try {
    const read = vi.fn(async (id: string) => ({ text: id === "capture-1" ? "one" : "two", includeInNotes: false, updatedAt: null }));
    const save = vi.fn<NonNullable<LocalMeetings["draft"]>["save"]>(async () => ({ text: "", includeInNotes: false, updatedAt: null }));
    const api = apiWith([], { draft: { read, save } });
    const props = { data: fixtureData(), api, chrome: null, query: "", recording: liveStatus(), recordingControl: controlFake(liveStatus()) };
    const view = render(<LocalLibrary {...props} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
    const box = screen.getByRole("textbox", { name: labels.meetingDraftTitle }) as HTMLTextAreaElement;
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(box.value).toBe("one");
    fireEvent.change(box, { target: { value: "one edited" } });
    view.rerender(<LocalLibrary {...props} recording={liveStatus({ sessionId: "capture-2", live: null })} />);
    const next = screen.getByRole("textbox", { name: labels.meetingDraftTitle }) as HTMLTextAreaElement;
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(next.value).toBe("two");
    fireEvent.change(next, { target: { value: "two edited" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });
    // The interrupted draft lands on its own capture; capture-2 only ever sees its own words.
    expect(save.mock.calls.some(([id, text]) => id === "capture-1" && text === "one edited")).toBe(true);
    expect(save.mock.calls.filter(([id]) => id === "capture-2").every(([, text]) => text === "two edited")).toBe(true);
  } finally { vi.useRealTimers(); }
});

it("keeps typed notes local unless this recording opts into note generation", async () => {
  vi.useFakeTimers();
  try {
    const draft = draftFake();
    const api = apiWith([], { draft });
    library({ api, recording: liveStatus() });
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.libraryUiRecordingNow) }));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    // The question comes with the first word.
    expect(screen.queryByText(labels.meetingDraftPrivacy)).toBeNull();
    fireEvent.change(screen.getByRole("textbox", { name: labels.meetingDraftTitle }), { target: { value: "note" } });
    expect(screen.getByText(labels.meetingDraftPrivacy)).toBeTruthy();
    const optin = screen.getByRole("checkbox", { name: labels.meetingDraftInclude }) as HTMLInputElement;
    expect(optin.checked).toBe(false);
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    fireEvent.click(optin);
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(draft.save).toHaveBeenCalledWith("capture-1", "note", true);
  } finally { vi.useRealTimers(); }
});

it("shows the original saved draft on completed and failed recordings", async () => {
  const row: MeetingRow = { id: "kept-draft", title: "Kept draft", tldr: "", phase: "complete", createdAt: 0, provider: null, model: null };
  const draft = draftFake("# Saved markdown");
  const api = apiWith([row], { draft });
  api.detail = vi.fn(async () => savedDetail(row, "complete", { title: row.title ?? row.id, tldr: "", topics: [], decisions: [], promises: [] }));
  const first = library({ api, recording: undefined });
  await screen.findByDisplayValue("# Saved markdown");
  // Transcription or note generation failing never removes the person's words.
  api.detail = vi.fn(async () => savedDetail(row, "failed", null));
  first.view.rerender(<LocalLibrary {...first.props} key="failed-again" />);
  await screen.findByDisplayValue("# Saved markdown");
  expect(await screen.findByText(labels.meetingFailed)).toBeTruthy();
});

it("keeps the saved draft read-only until a failed read succeeds on retry", async () => {
  vi.useFakeTimers();
  try {
    const stored = { text: "# Original notes typed during the call", includeInNotes: true, updatedAt: 1 };
    const draft = {
      read: vi.fn<NonNullable<LocalMeetings["draft"]>["read"]>(async () => { throw new Error("daemon busy"); }),
      save: vi.fn<NonNullable<LocalMeetings["draft"]>["save"]>(async () => stored),
    };
    render(<MeetingDraftEditor draft={draft} meetingId="m1" />);
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    const box = screen.getByRole("textbox", { name: labels.meetingDraftTitle }) as HTMLTextAreaElement;
    expect(box.disabled).toBe(true);
    expect(screen.queryByRole("checkbox", { name: labels.meetingDraftInclude })).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain(labels.meetingDraftLoadError);
    draft.read.mockImplementation(async () => stored);
    fireEvent.click(screen.getByRole("button", { name: labels.meetingRetry }));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(box.disabled).toBe(false);
    expect(box.value).toBe("# Original notes typed during the call");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(draft.save).not.toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});
