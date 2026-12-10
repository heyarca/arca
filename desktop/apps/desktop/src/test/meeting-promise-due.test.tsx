import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { MeetingPromiseAction } from "../components/MeetingPromiseAction";
import type { LocalDetail, LocalMeetings } from "../data/localMeetings";
import { MeetingHandoffContext } from "../data/meetingHandoff";
import type { HarnessData } from "../data/harness";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const detail: LocalDetail = {
  downloaded: 0, total: 0, actionRevision: "rev1",
  meeting: {
    id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
    segments: [{ startMs: 0, endMs: 2000, text: "I will send the report.", channel: "mic" }],
    durationMs: 2000, transcriptionMs: 0, notesMs: 0, error: null,
    notes: {
      title: "Planning", tldr: "Report is due.", topics: [], decisions: [],
      promises: [{ receipt: "p-1", who: "Me", what: "Draft the summary email", due: "2026-12-04", segment: 0, beneficiary: null }],
    },
    participants: [],
  },
  promiseStates: { "p-1": { seq: 7, status: "open", dueAt: null, dueLocalDate: "2026-12-18", dueTimezone: "Asia/Seoul" } },
};

function mount() {
  const api: LocalMeetings = {
    list: vi.fn().mockResolvedValue({ meetings: [{ id: "m1", createdAt: detail.meeting.createdAt, phase: "complete", title: "Planning", tldr: null, provider: null, model: null }], promises: [] }),
    detail: vi.fn(async () => detail),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    editPromiseDue: vi.fn(async (_id, input) => ({
      seq: input.expectedSeq + 1, status: "open", dueAt: null,
      dueLocalDate: input.due, dueTimezone: "Asia/Seoul",
    })),
  };
  render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
  return api;
}

it("tracks the corrected ledger date and marks it apart from the note's extraction", async () => {
  mount();
  await screen.findByText(en.meetingDueEdit);
  const row = document.querySelector<HTMLElement>('[data-note-ref="promise:0"]')!;
  // The ledger date is effective; the note keeps the originally extracted one.
  expect(row.textContent).toContain("2026-12-18");
  expect(row.textContent).not.toContain("2026-12-04");
  const marker = row.querySelector<HTMLElement>(".meeting-due-corrected")!;
  expect(marker.textContent).toContain(en.meetingDueCorrected);
  expect(marker.getAttribute("title")).toBe(en.meetingDueOriginal.replace("{date}", "2026-12-04"));
});

it("saves a corrected date against the seen ledger head and clears it explicitly", async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const api = mount();
  await screen.findByText(en.meetingDueEdit);
  const row = document.querySelector<HTMLElement>('[data-note-ref="promise:0"]')!;
  fireEvent.click(within(row).getByRole("button", { name: en.meetingDueEdit }));
  const dialog = screen.getByRole("dialog", { name: en.meetingDueEditTitle });
  const date = within(dialog).getByLabelText(en.todoDueLabel) as HTMLInputElement;
  expect(date.value).toBe("2026-12-18");
  fireEvent.change(date, { target: { value: "2026-12-22" } });
  fireEvent.click(within(dialog).getByRole("button", { name: en.meetingSpeakerSave }));
  expect(api.editPromiseDue).toHaveBeenCalledWith("m1", expect.objectContaining({
    receipt: "p-1", due: "2026-12-22", expectedSeq: 7,
  }));
  // The sheet closes once the ledger accepted the edit; wait for it before clearing.
  await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: en.meetingDueEditTitle })).toBeNull());
  fireEvent.click(within(row).getByRole("button", { name: en.meetingDueEdit }));
  fireEvent.click(within(screen.getByRole("dialog", { name: en.meetingDueEditTitle })).getByRole("button", { name: en.meetingDueRemove }));
  expect(api.editPromiseDue).toHaveBeenCalledWith("m1", expect.objectContaining({ receipt: "p-1", due: null, expectedSeq: 7 }));
});

it("does not put a cleared deadline back into a worker or calendar draft", () => {
  const open = vi.fn();
  const openCalendar = vi.fn();
  render(
    <MeetingHandoffContext.Provider value={{ owner: "owner-id", ownerName: "Riley", open, openCalendar,
      harness: { getRun: vi.fn() } as unknown as HarnessData }}>
      <MeetingPromiseAction
        promise={{ receipt: "p-1", who: "Me", what: "Draft the summary email", due: "2026-12-04", segment: 0, beneficiary: null }}
        meetingId="m1" index={0} title="Planning" summary="Report is due." effectiveDue={null} />
    </MeetingHandoffContext.Provider>,
  );
  fireEvent.click(screen.getByRole("button", { name: en.meetingArcaIt }));
  expect(open).toHaveBeenCalledWith(expect.objectContaining({text: expect.stringContaining(en.meetingNoDue)}));
  expect(open.mock.calls[0]![0].text).not.toContain("2026-12-04");
  fireEvent.click(screen.getByRole("button", { name: en.meetingAddCalendar }));
  expect(openCalendar).toHaveBeenCalledWith(expect.objectContaining({draft: expect.objectContaining({date: ""})}));
});

it("hands the corrected deadline to the next draft instead of the note's original", async () => {
  const open = vi.fn();
  const context = {
    owner: "owner-id", ownerName: "Riley", open,
    harness: { getRun: vi.fn() } as unknown as HarnessData,
  };
  render(
    <MeetingHandoffContext.Provider value={context}>
      <MeetingPromiseAction
        promise={{ receipt: "p-1", who: "Me", what: "Draft the summary email", due: "2026-12-04", segment: 0, beneficiary: null }}
        meetingId="m1" index={0} title="Planning" summary="Report is due." effectiveDue="2026-12-18" />
    </MeetingHandoffContext.Provider>,
  );
  fireEvent.click(screen.getByRole("button", { name: en.meetingArcaIt }));
  expect(open).toHaveBeenCalledTimes(1);
  const target = open.mock.calls[0]![0] as { kind: string; text: string };
  expect(target.kind).toBe("draft");
  expect(target.text).toContain("2026-12-18");
  expect(target.text).not.toContain("2026-12-04");
});
