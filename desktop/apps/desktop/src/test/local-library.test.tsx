import { fixtureData } from "./fixtures";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalIndex, LocalMeetings } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";

const wikiData = fixtureData();
const labels = catalogs.en;
const empty: LocalIndex = { meetings: [], promises: [] };
function apiWith(list: LocalMeetings["list"]): LocalMeetings {
  return {
    list,
    detail: vi.fn(),
    import: vi.fn(),
    retry: vi.fn(),
    automatic: vi.fn(),
    setAutomatic: vi.fn(),
  };
}

it("does not claim the library is empty until the initial list completes", async () => {
  let complete!: (value: LocalIndex) => void;
  const api = apiWith(() => new Promise((resolve) => { complete = resolve; }));
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" liveStage={null} />);
  expect(screen.getByRole("status").textContent).toBe(labels.loading);
  expect(screen.queryByText(labels.meetingNoRecordings)).toBeNull();
  await act(async () => { complete(empty); });
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.getByText(labels.meetingNoRecordings)).toBeTruthy();
});

it("does not describe a failed initial read as an empty library", async () => {
  const api = apiWith(vi.fn().mockRejectedValue(new Error("synthetic unavailable daemon")));
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" liveStage={null} />);
  expect((await screen.findByRole("alert")).textContent).toBe(labels.meetingLoadError);
  expect(screen.queryByText(labels.meetingNoRecordings)).toBeNull();
  expect(screen.queryByText(labels.loading)).toBeNull();
});

it("shows an unmatched-search message without re-reading recordings or hiding list errors", async () => {
  vi.useFakeTimers();
  const list = vi.fn<LocalMeetings["list"]>()
    .mockResolvedValueOnce({ meetings: [{
      id: "fictional-meeting", title: "Juniper planning", tldr: null,
      createdAt: 0, phase: "complete", provider: null, model: null,
    }], promises: [] })
    .mockRejectedValue(new Error("synthetic unavailable daemon"));
  const api = apiWith(list);
  const view = render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" liveStage={<p>Live stage</p>} />);
  await act(async () => {});
  expect(screen.getByRole("button", { name: /Juniper planning/ })).toBeTruthy();
  await act(async () => { await vi.advanceTimersToNextTimerAsync(); });
  expect(screen.getByRole("alert").textContent).toBe(labels.meetingLoadError);
  const reads = list.mock.calls.length;
  view.rerender(<LocalLibrary data={wikiData} api={api} chrome={null} query="unmatched" liveStage={<p>Live stage</p>} />);
  expect(screen.getByText(labels.libraryUiNoMatch)).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Juniper planning/ })).toBeNull();
  expect(screen.getByRole("alert").textContent).toBe(labels.meetingLoadError);
  view.rerender(<LocalLibrary data={wikiData} api={api} chrome={null} query="" liveStage={<p>Live stage</p>} />);
  expect(screen.getByRole("button", { name: /Juniper planning/ })).toBeTruthy();
  expect(screen.queryByText(labels.libraryUiNoMatch)).toBeNull();
  expect(list).toHaveBeenCalledTimes(reads);
});

it("opens a participant's recordings and returns to the original meeting", async () => {
  const rows = ["Juniper", "Cedar"].map((title, i) => ({
    id: String(i), title, people: ["Synthetic Ada"], projects: ["Synthetic Orchard"],
    tldr: "", phase: "complete" as const, createdAt: 0, model: null, provider: null,
  }));
  const api = apiWith(async () => ({ meetings: rows, promises: [] }));
  api.detail = async (id) => {
    const row = rows.find(row => row.id === id);
    if (!row) throw new Error("Unknown fixture recording");
    return {
      downloaded: 0, total: 0,
      meeting: { ...row, durationMs: 0, transcriptionMs: 0, notesMs: 0, error: null, segments: [],
        notes: { title: row.title, tldr: "", topics: [{ title: "Team meeting log", body: "## Actions before Friday\n\n| Owner | Deliverable |\n|---|---|\n| Adam | Review |" }], decisions: [], promises: [] } },
    };
  };
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" liveStage={null} />);
  fireEvent.click(await screen.findByRole("button", { name: "Synthetic Ada" }));
  const detail = within(screen.getByRole("article"));
  fireEvent.click(detail.getByRole("button", { name: /Cedar/ }));
  expect(await screen.findByRole("heading", { name: "Cedar" })).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Actions before Friday" })).toBeTruthy();
  expect(screen.getByRole("cell", { name: "Adam" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.memoryBack }));
  expect(screen.getByRole("heading", { name: "Synthetic Ada" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.memoryBack }));
  expect(await screen.findByRole("heading", { name: "Juniper" })).toBeTruthy();
});
