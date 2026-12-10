import { fireEvent, render, screen } from "@testing-library/react";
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
  expect(screen.getByText(en.meetingPeopleConfirmed)).toBeTruthy();
});

it("edits exactly one same-name participant by email and preserves the other", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const api = mount();
  const edits = await screen.findAllByRole("button", { name: "Edit participant: Kim" });
  expect(edits.length).toBe(2);
  fireEvent.click(edits[0]!);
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
  fireEvent.click((await screen.findAllByRole("button", { name: "Edit participant: Kim" }))[1]!);
  fireEvent.click(screen.getByRole("button", { name: en.meetingPeopleRemove }));
  expect(api.removeParticipant).toHaveBeenCalledWith("m1", {
    revision: "rev1",
    from: { name: "Kim", email: "kim@second.example" },
  });
  expect(api.editParticipant).not.toHaveBeenCalled();
});
