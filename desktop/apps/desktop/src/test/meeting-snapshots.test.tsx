// Meeting snapshots in the note: a strip of the meeting window at its times, opened large on click,
// deleted with one button; nothing shows when there are none or the shell cannot serve them. Plus the
// "ask when a meeting starts" switch in General settings.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { NotchData, SystemData } from "../data/admin";
import type { LocalDetail, LocalMeeting, LocalMeetings } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const meeting: LocalMeeting = {
  id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
  segments: [{ startMs: 0, endMs: 1000, text: "Let's look at the roadmap.", channel: null }],
  durationMs: 120_000, transcriptionMs: 0, notesMs: 0, error: null,
  notes: { title: "Roadmap", tldr: "Q3 plan agreed.", topics: [], decisions: [], promises: [] },
};

function api(detail: Partial<LocalDetail>, extra: Partial<LocalMeetings> = {}): LocalMeetings {
  return {
    list: vi.fn(),
    library: vi.fn().mockResolvedValue([{ id: "m1", title: "Roadmap", tldr: "Q3 plan agreed.", createdAt: meeting.createdAt, phase: "complete", provider: null, model: null }]),
    detail: vi.fn().mockResolvedValue({ meeting, downloaded: 0, total: 0, ...detail }),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    snapshotUrl: (id, at) => `http://proxy.test/v3/meetings/${id}/snapshots/${at}`,
    deleteSnapshots: vi.fn().mockResolvedValue(undefined),
    ...extra,
  };
}

it("shows the meeting window at its times and opens one large", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  render(<LocalLibrary data={fixtureData()} api={api({ snapshots: [{ atMs: 2_000, text: "Q3 Roadmap" }, { atMs: 65_000, text: "" }] })}
    chrome={null} query="" liveStage={null} />);
  const card = await screen.findByRole("region", { name: en.meetingSnapshots });
  const shots = within(card).getAllByRole("button", { name: /Screen at/ });
  expect(shots.map((b) => b.getAttribute("aria-label"))).toEqual(["Screen at 0:02", "Screen at 1:05"]);
  expect(shots[0]!.getAttribute("title")).toBe("Q3 Roadmap");
  expect(card.querySelectorAll("img")[1]!.getAttribute("src")).toBe("http://proxy.test/v3/meetings/m1/snapshots/65000");
  expect(within(card).getByText(en.meetingSnapshotsNote)).toBeTruthy();
  fireEvent.click(shots[1]!);
  const preview = await screen.findByRole("dialog", { name: "Screen at 1:05" });
  expect(preview.querySelector("img")!.getAttribute("src")).toBe("http://proxy.test/v3/meetings/m1/snapshots/65000");
});

it("deletes the screens and says so when it could not", async () => {
  const meetings = api({ snapshots: [{ atMs: 2_000, text: "" }] });
  const { unmount } = render(<LocalLibrary data={fixtureData()} api={meetings} chrome={null} query="" liveStage={null} />);
  const card = await screen.findByRole("region", { name: en.meetingSnapshots });
  await act(async () => { fireEvent.click(within(card).getByRole("button", { name: en.meetingSnapshotsDelete })); });
  expect(meetings.deleteSnapshots).toHaveBeenCalledWith("m1");
  await waitFor(() => expect(screen.queryByRole("region", { name: en.meetingSnapshots })).toBeNull());
  unmount();

  const failing = api({ snapshots: [{ atMs: 2_000, text: "" }] }, { deleteSnapshots: vi.fn().mockRejectedValue(new Error("no")) });
  render(<LocalLibrary data={fixtureData()} api={failing} chrome={null} query="" liveStage={null} />);
  const again = await screen.findByRole("region", { name: en.meetingSnapshots });
  await act(async () => { fireEvent.click(within(again).getByRole("button", { name: en.meetingSnapshotsDelete })); });
  expect(await within(again).findByRole("alert")).toHaveProperty("textContent", en.meetingSnapshotsDeleteFailed);
});

it("shows no screens box without snapshots or without a way to load them", async () => {
  const { unmount } = render(<LocalLibrary data={fixtureData()} api={api({ snapshots: [] })} chrome={null} query="" liveStage={null} />);
  await screen.findByText("Q3 plan agreed.");
  expect(screen.queryByRole("region", { name: en.meetingSnapshots })).toBeNull();
  unmount();
  render(<LocalLibrary data={fixtureData()} api={api({ snapshots: [{ atMs: 1, text: "" }] }, { snapshotUrl: undefined })} chrome={null} query="" liveStage={null} />);
  await screen.findByText("Q3 plan agreed.");
  expect(screen.queryByRole("region", { name: en.meetingSnapshots })).toBeNull();
});

it("turns the meeting prompt off and on from General settings, only while the notch is on", async () => {
  let ask = true;
  const notch: NotchData = {
    enabled: async () => true, setEnabled: async (on) => on,
    meetingPrompt: async () => ask, setMeetingPrompt: vi.fn(async (on: boolean) => { ask = on; return on; }),
    onOpenMeeting: () => () => {}, onAttach: () => () => {},
  };
  const system: SystemData = { openLogs: async () => {}, loginItem: async () => false, setLoginItem: async (open) => open, notch,
    updates: { status: async () => ({ version: "0.1.0", feed: false, auto: false, state: "latest" as const, checkedAt: null }),
      check: async () => ({ version: "0.1.0", feed: false, auto: false, state: "latest" as const, checkedAt: null }),
      setAuto: async (auto) => ({ version: "0.1.0", feed: false, auto, state: "latest" as const, checkedAt: null }) } };
  render(<App data={fixtureData({ system })} />);
  fireEvent.click(await screen.findByRole("button", { name: en.account }));
  fireEvent.click(await screen.findByRole("tab", { name: en.saGeneral }));
  const toggle = (await screen.findByRole("switch", { name: en.saNotchMeetings })) as HTMLInputElement;
  await waitFor(() => expect(toggle.checked).toBe(true));
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.checked).toBe(false));
  expect(notch.setMeetingPrompt).toHaveBeenCalledWith(false);
  fireEvent.click(screen.getByRole("switch", { name: en.saNotch }));
  await waitFor(() => expect(screen.queryByRole("switch", { name: en.saNotchMeetings })).toBeNull());
});
