import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalDetail, LocalMeeting, LocalMeetings } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const meeting: LocalMeeting = {
  id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
  segments: [{ startMs: 0, endMs: 2000, text: "We will ship this month.", channel: "mic" }],
  durationMs: 2000, transcriptionMs: 0, notesMs: 0, error: null,
  notes: {
    title: "Planning", tldr: "Release this week.",
    topics: [{ title: "Next steps", body: "Share the report." }],
    decisions: ["We decided to ship."],
    promises: [{ receipt: "p-1", who: "Mina", what: "Send report", due: "2026-12-04", segment: 0, beneficiary: null }],
  },
  participants: [{ name: "Mina", email: null, source: "transcript", personId: "person-1", confirmed: false }],
};
const detail: LocalDetail = {
  meeting, downloaded: 0, total: 0, actionRevision: "rev1", canResummarize: true,
  canCorrectNotes: true, noteCorrectionUndoable: false,
  promiseStates: { "p-1": { seq: 3, status: "open", dueAt: null, dueLocalDate: "2026-12-04", dueTimezone: "UTC" } },
};
const proposal = {
  revision: "rev1",
  edits: { summary: [{ op: "replace", pos: "1#AB", lines: ["Release this month."] }] },
  changes: [{ section: "summary" as const, index: 0, before: "Release this week.", after: "Release this month." }],
};

function mount(overrides: Partial<LocalDetail> = {}) {
  let current: LocalDetail = { ...detail, ...overrides };
  const api: LocalMeetings = {
    list: vi.fn().mockResolvedValue({ meetings: [{ id: "m1", createdAt: meeting.createdAt, phase: "complete", title: "Planning", tldr: null, provider: null, model: null }], promises: [] }),
    detail: vi.fn(async () => current),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    correctNote: vi.fn(async () => proposal),
    applyNoteCorrection: vi.fn(async () => ({ changed: true, revision: "rev2" })),
    undoNoteCorrection: vi.fn(async () => ({ changed: true, revision: "rev3" })),
  };
  const view = render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
  return { api, view, setCurrent: (next: LocalDetail) => { current = next; } };
}

it("proposes the exact change, applies it explicitly, and offers undo while it is current", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const { api, setCurrent } = mount();
  expect(screen.queryByText(en.meetingCorrectNoteApplied)).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: en.meetingCorrectNote }));
  const dialog = screen.getByRole("dialog", { name: en.meetingCorrectNoteTitle });
  fireEvent.change(screen.getByLabelText(en.meetingCorrectNoteRequest), { target: { value: "say this month" } });
  fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNotePropose }));
  const shown = await screen.findByText("Release this month.");
  expect(shown.closest("dialog")).not.toBeNull();
  expect(within(dialog).getByText("Release this week.")).toBeTruthy();
  expect(api.correctNote).toHaveBeenCalledWith("m1", { expectedRevision: "rev1", request: "say this month" });
  // Nothing is saved until the explicit apply.
  expect(api.applyNoteCorrection).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNoteApply }));
  expect(await screen.findByText(en.meetingCorrectNoteApplied)).toBeTruthy();
  expect(api.applyNoteCorrection).toHaveBeenCalledWith("m1", { revision: "rev1", edits: proposal.edits });
  // The detail now reports the applied revision; undo stays available while it is current.
  setCurrent({ ...detail, actionRevision: "rev2", noteCorrectionUndoable: true,
    meeting: { ...meeting, notes: { ...meeting.notes!, tldr: "Release this month." } } });
  // The detail poll reports the applied revision within ~1.5 s.
  const undo = await screen.findByRole("button", { name: en.meetingCorrectNoteUndo }, { timeout: 3000 });
  fireEvent.click(undo);
  expect(await screen.findByText(en.meetingCorrectNoteUndone)).toBeTruthy();
  expect(api.undoNoteCorrection).toHaveBeenCalledWith("m1", { expectedRevision: "rev2" });
});

it("reports an empty proposal without touching the note", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const { api } = mount();
  fireEvent.click(await screen.findByRole("button", { name: en.meetingCorrectNote }));
  fireEvent.change(screen.getByLabelText(en.meetingCorrectNoteRequest), { target: { value: "already fine" } });
  api.correctNote = vi.fn(async () => ({ ...proposal, changes: [] }));
  fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNotePropose }));
  expect(await screen.findByText(en.meetingCorrectNoteNoChange)).toBeTruthy();
  expect(api.applyNoteCorrection).not.toHaveBeenCalled();
});

it("maps a stale view to the refresh hint instead of a generic failure", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const { api } = mount();
  fireEvent.click(await screen.findByRole("button", { name: en.meetingCorrectNote }));
  fireEvent.change(screen.getByLabelText(en.meetingCorrectNoteRequest), { target: { value: "x" } });
  api.correctNote = vi.fn(async () => {
    throw { message: "the recording changed; try again with its latest notes" };
  });
  fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNotePropose }));
  expect(await screen.findByText(en.meetingActionsChanged)).toBeTruthy();
});

it("a second correction right after an apply is proposed against the applied revision", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const { api, setCurrent } = mount();
  vi.mocked(api.applyNoteCorrection!).mockImplementation(async () => {
    setCurrent({ ...detail, actionRevision: "rev2", meeting: { ...meeting, notes: { ...meeting.notes!, tldr: "Release this month." } } });
    return { changed: true, revision: "rev2" };
  });
  const request = async (text: string) => {
    await vi.waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: en.meetingCorrectNote }).disabled).toBe(false), { timeout: 1000 });
    fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNote }));
    fireEvent.change(screen.getByLabelText(en.meetingCorrectNoteRequest), { target: { value: text } });
    fireEvent.click(screen.getByRole("button", { name: en.meetingCorrectNotePropose }));
  };
  await screen.findByRole("button", { name: en.meetingCorrectNote });
  await request("say this month");
  fireEvent.click(await screen.findByRole("button", { name: en.meetingCorrectNoteApply }));
  expect(await screen.findByText(en.meetingCorrectNoteApplied)).toBeTruthy();
  await request("name the owner");
  await vi.waitFor(() => expect(api.correctNote).toHaveBeenCalledTimes(2));
  expect(vi.mocked(api.correctNote!).mock.calls.map(([, input]) => input.expectedRevision)).toEqual(["rev1", "rev2"]);
});
