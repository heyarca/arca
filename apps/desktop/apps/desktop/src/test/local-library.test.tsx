import { fixtureData } from "./fixtures";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalIndex, LocalMeetings } from "../data/localMeetings";
import { Library } from "../screens/Library";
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

it("keeps one Auto Yes exclusion and one transfer control across idle refreshes and recording changes", async () => {
  vi.useFakeTimers();
  const rows = ["First recording", "Second recording"].map((title, i) => ({
    id: String(i), title, tldr: null, phase: "complete" as const, createdAt: 2 - i, provider: null, model: null,
  }));
  const api = apiWith(async () => ({ meetings: rows, promises: [] }));
  const exclude = vi.fn(async (_id: string, value: boolean) => value);
  api.autoYes = { read: vi.fn(), update: vi.fn(), choices: vi.fn(), excluded: async () => false, exclude };
  api.deviceTransfer = { list: vi.fn(), start: vi.fn(), revoke: vi.fn(), allowOnce: vi.fn() };
  api.detail = vi.fn(async (id: string) => ({
    downloaded: 0, total: 0,
    meeting: { ...rows[Number(id)]!, durationMs: 1000, transcriptionMs: 0, notesMs: 0, error: null, notes: null, segments: [] },
  }));
  const view = render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
  try {
    await act(async () => {});
    // What leaves this Mac is folded at the end of the recording.
    const options = () => screen.getByText(labels.meetingOptions).closest("details")!;
    expect(options().open).toBe(false);
    fireEvent.click(screen.getByText(labels.meetingOptions));
    expect(options().open).toBe(true);
    const checkbox = () => screen.getByRole<HTMLInputElement>("checkbox", { name: new RegExp(labels["autoYes.exclude"]) });
    const original = checkbox();
    await act(async () => { fireEvent.click(original); });
    for (let tick = 0; tick < 6; tick++) await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(vi.mocked(api.detail).mock.calls.length).toBeGreaterThan(5);
    expect(screen.getAllByText(labels["autoYes.exclude"])).toHaveLength(1);
    expect(checkbox()).toBe(original);
    expect(checkbox().checked).toBe(true);
    expect(screen.getAllByRole("button", { name: labels.meetingDevicesOnceTitle })).toHaveLength(1);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: /Second recording/ })); });
    expect(checkbox().checked).toBe(false);
    await act(async () => { fireEvent.click(checkbox()); });
    expect(exclude.mock.calls).toEqual([["0", true], ["1", true]]);
  } finally {
    view.unmount();
    vi.useRealTimers();
  }
});

it("does not claim the library is empty until the initial list completes", async () => {
  let complete!: (value: LocalIndex) => void;
  const api = apiWith(() => new Promise((resolve) => { complete = resolve; }));
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
  expect(screen.getByRole("status").textContent).toBe(labels.loading);
  expect(screen.queryByText(labels.meetingNoRecordings)).toBeNull();
  await act(async () => { complete(empty); });
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.getByText(labels.meetingNoRecordings)).toBeTruthy();
});

it("does not describe a failed initial read as an empty library", async () => {
  const api = apiWith(vi.fn().mockRejectedValue(new Error("synthetic unavailable daemon")));
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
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
  const view = render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
  await act(async () => {});
  expect(screen.getByRole("button", { name: /Juniper planning/ })).toBeTruthy();
  await act(async () => { await vi.advanceTimersToNextTimerAsync(); });
  expect(screen.getByRole("alert").textContent).toBe(labels.meetingLoadError);
  const reads = list.mock.calls.length;
  view.rerender(<LocalLibrary data={wikiData} api={api} chrome={null} query="unmatched" />);
  expect(screen.getByText(labels.libraryUiNoMatch, { selector: ".swiftLib-noMatch" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Juniper planning/ })).toBeNull();
  expect(screen.getByRole("alert").textContent).toBe(labels.meetingLoadError);
  view.rerender(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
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
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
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

it("opens the Brain dossier by participant ID even before the list refreshes", async () => {
  const row = { id: "fixture-call", title: "Planning", people: [], tldr: "", phase: "complete" as const, createdAt: 0, model: null, provider: null };
  const api = apiWith(async () => ({ meetings: [row], promises: [] }));
  api.detail = async () => ({ downloaded: 0, total: 0, meeting: { ...row, durationMs: 1000, transcriptionMs: 0, notesMs: 0,
    error: null, notes: null, segments: [], participants: [{ name: "Guest", email: null, source: "transcript", personId: "guest-id" }] } });
  const memoryEntity = vi.fn(async (id: string) => ({ entity: { id, kind: "person" as const, name: "Guest dossier" },
    facts: [], history: [], owedBy: [], owedTo: [], links: [],
    events: [{ eventId: "event", channel: "recording" as const, occurredAt: 0, threadId: null, meetingId: row.id, title: row.title }] }));
  const data = fixtureData({ localMeetings: api, memoryEntity, memoryIndex: async () => ({ ownerId: "recorder",
    entries: [{ id: "guest-id", kind: "person", name: "Guest", lastAt: 0, role: null, org: null }], promises: [], decisions: [] }) });
  render(<Library data={data} relay={null} openProfile={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "Guest" }));
  expect(await screen.findByText("Guest dossier")).toBeTruthy();
  expect(memoryEntity).toHaveBeenCalledWith("guest-id");
});

it("starts a finished recording with its to-dos and summary, and names what wrote it only in the options", async () => {
  const row = { id: "r", title: "Planning", tldr: "Ship on Friday.", phase: "complete" as const, createdAt: 0, durationMs: 18 * 60_000, provider: "codex", model: "gpt-6.2-sol" };
  const api = apiWith(async () => ({ meetings: [row], promises: [] }));
  api.draft = { read: vi.fn(async () => ({ text: "", includeInNotes: false, updatedAt: null })), save: vi.fn() };
  api.getAudio = async () => null;
  api.detail = async () => ({ downloaded: 0, total: 0, meeting: { ...row, transcriptionMs: 0, notesMs: 0, error: null, transcription: "local" as const,
    segments: [{ startMs: 1000, endMs: 2000, text: "I will write the plan.", channel: "mic" }],
    notes: { title: "Planning", tldr: "Ship on Friday.", decisions: ["Ship it"], topics: [{ title: "Context", body: "The client agreed." }],
      promises: [{ receipt: null, who: "Alex", what: "Write the plan", due: null, segment: 0, beneficiary: null }] } } });
  render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
  const page = within(await screen.findByRole("article"));
  expect(page.getAllByRole("heading").map((heading) => heading.textContent)).toEqual(
    ["Planning", labels.todosTitle, labels.summary, labels.decisions, "Context", labels.meetingDraftTitle]);
  // The list says when it was and how long, without a picture or the start of the notes.
  const listed = screen.getByRole("button", { name: /Planning/ });
  expect(listed.querySelector("svg, img")).toBeNull();
  expect(listed.textContent).toMatch(/^Planning\d{1,2}:\d{2} [AP]M · 18 min$/);
  // Notes of one's own ask nothing until there is a word in them.
  expect(page.queryByRole("checkbox")).toBeNull();
  // A missing sound file matters where it would be played from.
  expect(page.queryByText(labels.meetingAudioMissing)).toBeNull();
  fireEvent.click(page.getByRole("tab", { name: labels.transcript }));
  expect(page.getByText(labels.meetingAudioMissing)).toBeTruthy();
  const options = page.getByText(labels.meetingOptions).closest("details")!;
  expect(options.textContent).toContain(labels.meetingScribeStatusLocal);
  expect(options.textContent).toContain("GPT-6.2 Sol");
});

it("says 0 seconds for a finished recording without sound, and no length while it is not known", async () => {
  const row = { id: "r", title: "Planning", tldr: null, createdAt: 0, durationMs: 0, provider: null, model: null };
  const show = async (phase: "complete" | "transcribing") => {
    const api = apiWith(async () => ({ meetings: [{ ...row, phase }], promises: [] }));
    api.detail = async () => ({ downloaded: 0, total: 0, meeting: { ...row, phase, transcriptionMs: 0, notesMs: 0, error: null, notes: null, segments: [] } });
    const view = render(<LocalLibrary data={wikiData} api={api} chrome={null} query="" />);
    const heading = await within(await screen.findByRole("article")).findByRole("heading", { name: /Planning/ });
    const texts = [screen.getByRole("button", { name: /Planning/ }).textContent, heading.nextElementSibling!.textContent];
    view.unmount();
    return texts;
  };
  for (const text of await show("complete")) expect(text).toMatch(/ · 0 sec/);
  for (const text of await show("transcribing")) expect(text).not.toMatch(/ · 0/);
});
