import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { RecordingData } from "../data/recording";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
async function openOptions() {
  const idle = { phase: "idle" as const, elapsedMs: 0, sessionId: null, recoverable: false, generation: 0 };
  const recording = {
    start: vi.fn(async () => ({ ...idle, phase: "recording" as const, sessionId: "synthetic" })), status: async () => idle, pause: vi.fn(), resume: vi.fn(), stop: vi.fn(),
    recover: vi.fn(), subscribe: async () => () => {},
  } satisfies RecordingData;
  const meetings = {
    list: async () => ({ meetings: [], promises: [] }), detail: vi.fn(), retry: vi.fn(),
    scribe: vi.fn(async () => ({ scope: "test-profile-scope", automatic: false })),
    automatic: async () => false, setAutomatic: async (enabled: boolean) => enabled, import: vi.fn(async () => "synthetic"),
  };
  render(<App data={fixtureData({ localMeetings: meetings })} recording={recording} />);
  await screen.findByRole("group", { name: en.recordingControls });
  expect(screen.queryByText(en.meetingScribeOptions)).toBeNull();
  expect(meetings.scribe).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: en.account }));
  fireEvent.click(await screen.findByRole("tab", { name: en["settingsUi.recording"] }));
  const panel = await screen.findByRole("region", { name: en.meetingScribeOptions });
  const cloud = await within(panel).findByText(en.meetingScribeAllowOnce);
  expect(recording.start).not.toHaveBeenCalled();
  return { panel, cloud, meetings, recording };
}

it("moves the local-only recording choice into Settings and preserves the usual Record action", async () => {
  const { panel, recording } = await openOptions();
  fireEvent.click(within(panel).getByRole("button", { name: en.meetingScribeStart }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(recording.start).toHaveBeenCalledExactlyOnceWith(true, { transcription: "local" });
  expect(screen.queryByText(en.meetingScribeOptions)).toBeNull();
  fireEvent.click(within(screen.getByRole("group", { name: en.recordingControls })).getByRole("button", { name: en.record }));
  await waitFor(() => expect(recording.start).toHaveBeenLastCalledWith(true));
});

it("binds one-time cloud approval to the WAV imported from Settings", async () => {
  const { panel, cloud, meetings, recording } = await openOptions();
  fireEvent.click(cloud);
  expect(meetings.import).not.toHaveBeenCalled();
  const file = new File(["fixture"], "fixture.wav", { type: "audio/wav" });
  fireEvent.change(panel.querySelector("input[type=file]")!, { target: { files: [file] } });
  await waitFor(() => expect(meetings.import).toHaveBeenCalledExactlyOnceWith(file, { transcription: "allowOnce", scribeScope: "test-profile-scope" }));
  expect(recording.start).not.toHaveBeenCalled();
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});
