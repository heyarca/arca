import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { LocalMeeting, LocalMeetingAudio, LocalMeetings } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const meeting: LocalMeeting = {
  id: "failed", createdAt: 0, phase: "failed", provider: null, model: null, notes: null,
  durationMs: 16_000, transcriptionMs: 0, notesMs: 0, error: "Synthetic note failure",
  segments: [
    { startMs: 2_000, endMs: 2_500, text: "Microphone text", channel: "mic" },
    { startMs: 4_000, endMs: 4_500, text: "System text", channel: "system" },
    { startMs: 8_000, endMs: 8_500, text: "System gap", channel: "system" },
    { startMs: 13_000, endMs: 13_500, text: "Both tracks present again", channel: "system" },
    { startMs: 15_000, endMs: 15_500, text: "Unlabeled text", channel: null },
    { startMs: 16_000, endMs: 16_000, text: "Past microphone audio", channel: "mic" },
  ],
};
const audioSource: LocalMeetingAudio = {
  url: "http://127.0.0.1:1234/synthetic.wav", durationSeconds: 16, peaks: [],
  channelRangesSeconds: { mic: [{ start: 0, end: 16 }], system: [{ start: 0, end: 5 }, { start: 12, end: 14 }] },
};

function mount(getAudio: LocalMeetings["getAudio"]) {
  const rows = [meeting, { ...meeting, id: "missing" }].map((m, i) => ({
    ...m, title: i === 0 ? "Failed notes" : "Missing audio", tldr: null,
  }));
  const api: LocalMeetings = {
    list: async () => ({ meetings: rows, promises: [] }),
    detail: async (id) => ({ meeting: rows.find((m) => m.id === id)!, downloaded: 0, total: 0 }),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn(), setAutomatic: vi.fn(), getAudio,
  };
  return render(<LocalLibrary api={api} data={fixtureData()} chrome={null} query="" />);
}
async function decoded() {
  await waitFor(() => expect(document.querySelector("audio")).not.toBeNull());
  const audio = document.querySelector("audio")!;
  Object.defineProperty(audio, "duration", { value: audioSource.durationSeconds });
  fireEvent.loadedMetadata(audio);
  return audio;
}

beforeEach(() => {
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
});

it("plays failed-note audio independently and seeks only into playable transcript channels", async () => {
  mount(async () => audioSource);
  const media = await decoded();
  const player = screen.getByRole("group", { name: labels.meetingAudioPlayer });
  expect(screen.getByText(labels.meetingFailedHelp)).toBeTruthy();
  expect(screen.queryByText("Synthetic note failure")).toBeNull();
  expect(player.compareDocumentPosition(screen.getByRole("tablist")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(screen.getByRole("tab", { name: labels.transcript }));
  const seekTo = (time: string) => labels.meetingAudioSeekTo.replace("{time}", time);
  for (const [time, seconds] of [["0:02", 2], ["0:04", 4], ["0:13", 13], ["0:15", 15]] as const) {
    fireEvent.click(screen.getByRole("button", { name: seekTo(time) }));
    expect(media.currentTime).toBe(seconds);
  }
  expect(screen.queryByRole("button", { name: seekTo("0:08") })).toBeNull();
  expect(screen.queryByRole("button", { name: seekTo("0:16") })).toBeNull();
  const slider = screen.getByRole<HTMLInputElement>("slider", { name: labels.meetingAudioPosition });
  fireEvent.change(slider, { target: { value: "5" } });
  expect(media.currentTime).toBe(5);
  fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(media.currentTime).toBeCloseTo(5.8);
  expect(slider.getAttribute("aria-valuetext")).toBe("0:05 / 0:16");
  expect(media.play).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: labels.meetingAudioPlay }));
  expect(media.play).toHaveBeenCalledOnce();
  fireEvent.play(media);
  expect(screen.getByRole("button", { name: labels.meetingAudioPause })).toBeTruthy();
});

it("drops old media on selection and distinguishes missing bytes from a decoder failure", async () => {
  const view = mount(async (id) => id === "failed" ? audioSource : null);
  const media = await decoded();
  fireEvent.click(screen.getByRole("button", { name: /Missing audio/ }));
  fireEvent.click(await screen.findByRole("tab", { name: labels.transcript }));
  expect(await screen.findByText(labels.meetingAudioMissing)).toBeTruthy();
  expect(media.pause).toHaveBeenCalledOnce();
  expect(media.hasAttribute("src")).toBe(false);
  expect(view.container.querySelector("audio")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Failed notes/ }));
  const badStream = await decoded();
  fireEvent.error(badStream);
  expect(screen.getByText(labels.meetingAudioError)).toBeTruthy();
  expect(screen.queryByRole("slider", { name: labels.meetingAudioPosition })).toBeNull();
});

it("aborts a stale descriptor read and never attaches its response to the next meeting", async () => {
  let resolveLate!: (audio: LocalMeetingAudio) => void;
  const late = new Promise<LocalMeetingAudio>((resolve) => { resolveLate = resolve; });
  const read = vi.fn<NonNullable<LocalMeetings["getAudio"]>>((id) => id === "failed" ? late : Promise.resolve(null));
  const view = mount(read);
  await screen.findByRole("heading", { name: "Failed notes" });
  const signal = read.mock.calls[0]?.[1];
  fireEvent.click(screen.getByRole("button", { name: /Missing audio/ }));
  fireEvent.click(await screen.findByRole("tab", { name: labels.transcript }));
  expect(await screen.findByText(labels.meetingAudioMissing)).toBeTruthy();
  expect(signal?.aborted).toBe(true);
  await act(async () => { resolveLate(audioSource); });
  expect(view.container.querySelector("audio")).toBeNull();
  const current = read.mock.calls[1]?.[1];
  view.unmount();
  expect(current?.aborted).toBe(true);
});
