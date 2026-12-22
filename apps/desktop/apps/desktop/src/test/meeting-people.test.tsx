import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalDetail, LocalMeetings } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const detail: LocalDetail = {
  downloaded: 0, total: 0, actionRevision: "rev1",
  meeting: {
    id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
    segments: [{ startMs: 0, endMs: 2000, text: "See you, Kim.", channel: "mic" }],
    durationMs: 2000, transcriptionMs: 0, notesMs: 0, error: null, notes: null,
    // Two people share a display name; only the email says which one.
    participants: [
      { name: "Kim", email: "kim@first.example", source: "calendar", personId: "p-1", confirmed: false },
      { name: "Kim", email: "kim@second.example", source: "calendar", personId: "p-2", confirmed: true },
    ],
  },
};

function mount() {
  const api: LocalMeetings = {
    list: vi.fn().mockResolvedValue({ meetings: [{ id: "m1", createdAt: detail.meeting.createdAt, phase: "complete", title: null, tldr: null, provider: null, model: null }], promises: [] }),
    detail: vi.fn(async () => detail),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    editParticipant: vi.fn(async () => undefined),
    removeParticipant: vi.fn(async () => undefined),
  };
  render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
  return api;
}

it("shows imported evidence and user-confirmed corrections apart", async () => {
  mount();
  expect((await screen.findAllByText(en.meetingPeopleFromCalendar)).length).toBe(1);
  expect(screen.getByText(en.meetingPeopleConfirmed)).toBeTruthy();
});

it("tells same-name participants apart by email, or by source when there is no email", async () => {
  mount();
  await screen.findByRole("button", { name: "Edit participant: Kim (kim@first.example)" });
  const rows = [...document.querySelectorAll(".meeting-person")];
  expect(rows.map((row) => row.textContent)).toEqual([
    "Kim" + "kim@first.example" + en.meetingPeopleFromCalendar,
    "Kim" + "kim@second.example" + en.meetingPeopleConfirmed,
  ]);
  expect(screen.getByRole("button", { name: "Edit participant: Kim (kim@first.example)" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Edit participant: Kim (kim@second.example)" })).toBeTruthy();
  cleanup();
  const api: LocalMeetings = {
    list: vi.fn().mockResolvedValue({ meetings: [{ id: "m1", createdAt: detail.meeting.createdAt, phase: "complete", title: null, tldr: null, provider: null, model: null }], promises: [] }),
    detail: vi.fn(async () => ({ ...detail, meeting: { ...detail.meeting, participants: [
      { name: "Kim", email: null, source: "calendar" as const, personId: null, confirmed: false },
      { name: "Kim", email: null, source: "transcript" as const, personId: null, confirmed: false },
      { name: "Mina", email: "mina@example.com", source: "calendar" as const, personId: null, confirmed: false },
    ] } })),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    editParticipant: vi.fn(), removeParticipant: vi.fn(),
  };
  render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
  expect(await screen.findByRole("button", { name: `Edit participant: Kim (${en.meetingPeopleFromCalendar})` })).toBeTruthy();
  expect(screen.getByRole("button", { name: `Edit participant: Kim (${en.meetingPeopleFromTranscript})` })).toBeTruthy();
  // One Mina needs no word on where the name came from; it is in the tooltip.
  expect(screen.getByRole("button", { name: "Mina" }).closest("li")!.textContent).toBe("Mina");
  expect(screen.getByRole("button", { name: "Edit participant: Mina" }).title).toBe(`Edit participant: Mina\n${en.meetingPeopleFromCalendar}`);
  // A unique name stays as it was.
  expect(screen.getByRole("button", { name: "Edit participant: Mina" })).toBeTruthy();
  expect(screen.queryByText("mina@example.com")).toBeNull();
});

it("edits exactly one same-name participant by email and preserves the other", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const api = mount();
  fireEvent.click(await screen.findByRole("button", { name: "Edit participant: Kim (kim@first.example)" }));
  const dialog = screen.getByRole("dialog", { name: en.meetingPeopleEditTitle });
  fireEvent.change(screen.getByLabelText(en.meetingPeopleName), { target: { value: "Kim Park" } });
  fireEvent.click(screen.getByRole("button", { name: en.meetingSpeakerSave }));
  await vi.waitFor(() => expect(api.editParticipant).toHaveBeenCalled());
  await vi.waitFor(() => expect(dialog.getAttribute("open")).toBeNull());
  expect(api.editParticipant).toHaveBeenCalledWith("m1", {
    revision: "rev1",
    from: { name: "Kim", email: "kim@first.example" },
    to: { name: "Kim Park", email: "kim@first.example" },
  });
  expect(api.removeParticipant).not.toHaveBeenCalled();
});

it("removes an incorrect calendar attribution through the same dialog", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const api = mount();
  fireEvent.click(await screen.findByRole("button", { name: "Edit participant: Kim (kim@second.example)" }));
  fireEvent.click(screen.getByRole("button", { name: en.meetingPeopleRemove }));
  expect(api.removeParticipant).toHaveBeenCalledWith("m1", {
    revision: "rev1",
    from: { name: "Kim", email: "kim@second.example" },
  });
  expect(api.editParticipant).not.toHaveBeenCalled();
});

it("a second participant edit right after a save uses the revision that save produced", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  let current = detail;
  // The daemon hashes the whole meeting: each saved correction changes the revision.
  const editParticipant = vi.fn(async (_id: string, input: { revision: string; from: { name: string; email?: string | null }; to: { name: string; email?: string | null } }) => {
    if (input.revision !== current.actionRevision) throw { message: "the roster changed; reopen the meeting and try again" };
    const participants = current.meeting.participants!.map((p) => p.email === input.from.email ? { ...p, name: input.to.name, confirmed: true } : p);
    current = { ...current, actionRevision: current.actionRevision + "+", meeting: { ...current.meeting, participants } };
  });
  const api: LocalMeetings = {
    list: vi.fn().mockResolvedValue({ meetings: [{ id: "m1", createdAt: detail.meeting.createdAt, phase: "complete", title: null, tldr: null, provider: null, model: null }], promises: [] }),
    detail: vi.fn(async () => current),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    editParticipant, removeParticipant: vi.fn(),
  };
  render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
  const save = (button: HTMLElement, name: string) => {
    fireEvent.click(button);
    fireEvent.change(screen.getByLabelText(en.meetingPeopleName), { target: { value: name } });
    fireEvent.click(screen.getByRole("button", { name: en.meetingSpeakerSave }));
  };
  save(await screen.findByRole("button", { name: "Edit participant: Kim (kim@first.example)" }), "Kim Park");
  const next = await screen.findByRole("button", { name: "Edit participant: Kim" }, { timeout: 1000 });
  await vi.waitFor(() => expect((next as HTMLButtonElement).disabled).toBe(false), { timeout: 1000 });
  save(next, "Kim Lee");
  await vi.waitFor(() => expect(editParticipant).toHaveBeenCalledTimes(2));
  expect(editParticipant.mock.calls.map(([, input]) => input.revision)).toEqual(["rev1", "rev1+"]);
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.queryByRole("alert")).toBeNull();
});
