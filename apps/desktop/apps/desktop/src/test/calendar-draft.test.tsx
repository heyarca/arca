import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { draftFromPromise, draftProblem, draftReview, emptyDraft, isDate, readCalendarReceipt } from "../data/calendarEvents";
import type { CalendarClaim, CalendarEventApi, CalendarWriteOutcome, CalendarWriteRequest } from "../data/calendarEvents";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";
import { meetingHandoffFixture } from "./meeting-handoff-fixture";
import { openSelect, pickOption, selectTrigger, selectValue } from "./select";

const en = catalogs.en;

// A stub daemon: answers each create with the next outcome, and keeps a
// promise's request pending while its outcome is unknown, like the ledger.
function calendarApi(overrides: Partial<CalendarEventApi> = {}, outcomes: CalendarWriteOutcome[] = []) {
  const created: CalendarWriteRequest[] = [];
  const pending = new Map<string, CalendarWriteRequest>();
  const api: CalendarEventApi = {
    calendars: vi.fn<CalendarEventApi["calendars"]>(async () => ({ authorization: "fullAccess", calendars: [
      { id: "cal-home", title: "Home" }, { id: "cal-work", title: "Work" },
    ] })),
    grantAccess: vi.fn<CalendarEventApi["grantAccess"]>(async () => ({ authorization: "fullAccess" })),
    create: vi.fn(async (request: CalendarWriteRequest) => {
      created.push(request);
      const outcome = outcomes[created.length - 1];
      if (request.subject && (!outcome || outcome.status === "unconfirmed")) pending.set(request.subject, request);
      else if (request.subject) pending.delete(request.subject);
      if (!outcome) throw { code: "unavailable", message: "" };
      return { ...outcome, calendarId: request.calendarId };
    }),
    claim: vi.fn(async (subject: string): Promise<CalendarClaim> => {
      const request = pending.get(subject);
      return request ? { status: "pending", request } : { status: "none" };
    }),
    release: vi.fn(async (request: CalendarWriteRequest): Promise<CalendarWriteOutcome> => {
      if (request.subject) pending.delete(request.subject);
      return { status: "released", eventId: null, calendarId: request.calendarId };
    }),
  };
  return { api: { ...api, ...overrides }, created };
}

const promiseA = "arca:meeting-calendar:" + JSON.stringify(["synthetic-organization:synthetic-user", "sample-meeting", "receipt-1"]);
const promiseD = "arca:meeting-calendar:" + JSON.stringify(["synthetic-organization:synthetic-user", "sample-meeting", 3]);

async function openFirstPromise() {
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  await dialog.findByLabelText(en.calendarDraftStart);
  return dialog;
}

function fillTimes(dialog: ReturnType<typeof within>, start = "14:00", end = "15:30") {
  pickOption(en.calendarDraftCalendar, "Home", dialog);
  fireEvent.change(dialog.getByLabelText(en.calendarDraftStart), { target: { value: start } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEnd), { target: { value: end } });
}

function promiseScreen(api: CalendarEventApi) {
  const fixture = meetingHandoffFixture();
  // The promise actions live in the meeting detail, reached through Library.
  localStorage.setItem("arca:lastSpot", JSON.stringify({ place: "library" }));
  const view = render(<App data={{ ...fixture.data, calendarEvents: api }} harness={fixture.harness} />);
  return { fixture, view };
}

it("prefills only the known proposal fields and refuses to confirm until the choices are made", async () => {
  const { api, created } = calendarApi();
  const { view } = promiseScreen(api);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  expect((dialog.getByLabelText(en.calendarDraftEventTitle) as HTMLInputElement).value).toBe("후보 두 곳의 팀 요금제 비교표 작성");
  expect((dialog.getByLabelText(en.calendarDraftDate) as HTMLInputElement).value).toBe("2026-12-11");
  expect((dialog.getByLabelText(en.calendarDraftStart) as HTMLInputElement).value).toBe("");
  expect(created).toEqual([]);
  // Cancel writes nothing.
  fireEvent.click(dialog.getByRole("button", { name: en.cancel }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: en.calendarDraftTitle })).toBeNull());
  expect(created).toEqual([]);
  view.unmount();
});

it("shows the exact review and writes once through the confirmed form", async () => {
  const { api, created } = calendarApi({}, [{ status: "created", eventId: "event-1", calendarId: "cal-home" }]);
  localStorage.removeItem("arca:lastSpot");
  const { view } = promiseScreen(api);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  await dialog.findByLabelText(en.calendarDraftStart);
  pickOption(en.calendarDraftCalendar, "Work", dialog);
  fireEvent.change(dialog.getByLabelText(en.calendarDraftStart), { target: { value: "14:00" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEnd), { target: { value: "15:30" } });
  const review = dialog.getByTestId("calendar-review");
  expect(review.textContent).toContain("Work");
  expect(review.textContent).toContain("14:00–15:30");
  expect(review.textContent).toContain(Intl.DateTimeFormat().resolvedOptions().timeZone);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Work")));
  expect(created).toHaveLength(1);
  expect(created[0]).toMatchObject({ calendarId: "cal-work", title: "후보 두 곳의 팀 요금제 비교표 작성", date: "2026-12-11", startTime: "14:00", endTime: "15:30" });
  expect(created[0]!.idempotencyKey).toMatch(/^[0-9a-f-]{16,}$/i);
  // The receipt stays with the promise; the promise itself is unchanged.
  const key = "arca:meeting-calendar:" + JSON.stringify(["synthetic-organization:synthetic-user", "sample-meeting", "receipt-1"]);
  expect(readCalendarReceipt(key)).toEqual({ eventId: "event-1", calendarId: "cal-work" });
  await screen.findByText(en.meetingCalendarAdded);
  expect((await screen.findAllByRole("button", { name: en.meetingArcaIt })).length).toBeGreaterThan(0);
  view.unmount();
});

it("retries a lost reply with the same key and never creates a second event", async () => {
  // First confirm loses the reply; the retry finds the saved event.
  const outcomes: (CalendarWriteOutcome | null)[] = [
    null,
    { status: "duplicate", eventId: "event-1", calendarId: "cal-home" },
  ];
  const { api, created } = calendarApi({}, outcomes as CalendarWriteOutcome[]);
  promiseScreen(api);
  const dialog = await openFirstPromise();
  fillTimes(dialog);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(en.calendarDraftUnavailable);
  // The retry keeps the key, and the daemon answers with the recorded event.
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftRecheck }));
  await dialog.findByText(new RegExp(en.calendarDraftDuplicate.replace("{calendar}", "Home")));
  expect(created).toHaveLength(2);
  expect(created[0]!.idempotencyKey).toBe(created[1]!.idempotencyKey);
  expect(created[1]).toMatchObject({ title: created[0]!.title, date: created[0]!.date });
});

it("reports an unconfirmed outcome and keeps the key for a read-only recheck", async () => {
  const outcomes: (CalendarWriteOutcome | null)[] = [
    { status: "unconfirmed", eventId: null, calendarId: "cal-home" },
    { status: "adopted", eventId: "event-7", calendarId: "cal-home" },
  ];
  const { api, created } = calendarApi({}, outcomes as CalendarWriteOutcome[]);
  promiseScreen(api);
  const dialog = await openFirstPromise();
  fillTimes(dialog, "09:00", "10:00");
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(en.calendarDraftUnconfirmed);
  expect(created).toHaveLength(1);
  // The fields lock on the sent draft; the recheck adopts the marker without a second write offer.
  expect((dialog.getByLabelText(en.calendarDraftStart) as HTMLInputElement).disabled).toBe(true);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftRecheck }));
  await dialog.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Home")));
  expect(created).toHaveLength(2);
  expect(created[1]!.idempotencyKey).toBe(created[0]!.idempotencyKey);
});

for (const first of ["unconfirmed", "lost"] as const) {
  it(`reopening a promise after a ${first} reply replays the same request instead of writing it again`, async () => {
    const reply: CalendarWriteOutcome | null = first === "lost" ? null : { status: "unconfirmed", eventId: null, calendarId: "cal-home" };
    const { api, created } = calendarApi({}, [reply, { status: "adopted", eventId: "event-1", calendarId: "cal-home" }] as CalendarWriteOutcome[]);
    promiseScreen(api);
    const dialog = await openFirstPromise();
    fillTimes(dialog);
    fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
    await dialog.findByText(first === "lost" ? en.calendarDraftUnavailable : en.calendarDraftUnconfirmed);
    fireEvent.click(dialog.getByRole("button", { name: en.cancel }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: en.calendarDraftTitle })).toBeNull());
    // The promise still offers Add; the reopened form shows the sent draft, locked.
    const reopened = await openFirstPromise();
    expect(api.claim).toHaveBeenLastCalledWith(promiseA);
    await reopened.findByText(en.calendarDraftUnconfirmed);
    expect((reopened.getByLabelText(en.calendarDraftStart) as HTMLInputElement).value).toBe("14:00");
    expect((reopened.getByLabelText(en.calendarDraftStart) as HTMLInputElement).disabled).toBe(true);
    fireEvent.click(reopened.getByRole("button", { name: en.calendarDraftRecheck }));
    await reopened.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Home")));
    expect(created).toHaveLength(2);
    expect(created[1]).toEqual(created[0]);
    expect(created[0]!.subject).toBe(promiseA);
    expect(readCalendarReceipt(promiseA)).toEqual({ eventId: "event-1", calendarId: "cal-home" });
  });
}

it("releases an unconfirmed draft only on request, then lets the person edit and confirm it", async () => {
  const { api, created } = calendarApi({}, [
    { status: "unconfirmed", eventId: null, calendarId: "cal-home" },
    { status: "created", eventId: "event-2", calendarId: "cal-home" },
  ]);
  promiseScreen(api);
  const dialog = await openFirstPromise();
  fillTimes(dialog);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(en.calendarDraftUnconfirmed);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftRelease }));
  await dialog.findByText(en.calendarDraftReleased);
  expect(api.release).toHaveBeenCalledWith(created[0]);
  fireEvent.change(dialog.getByLabelText(en.calendarDraftStart), { target: { value: "16:00" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEnd), { target: { value: "17:00" } });
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Home")));
  expect(created[1]).toMatchObject({ startTime: "16:00", subject: promiseA });
  expect(created[1]!.idempotencyKey).not.toBe(created[0]!.idempotencyKey);
});

it("shows a promise's event a lost reply already saved instead of offering another write", async () => {
  const { api, created } = calendarApi({
    claim: vi.fn(async (): Promise<CalendarClaim> => ({ status: "created", eventId: "event-9", calendarId: "cal-work" })),
  });
  promiseScreen(api);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  await dialog.findByText(new RegExp(en.calendarDraftDuplicate.replace("{calendar}", "Work")));
  expect(readCalendarReceipt(promiseA)).toEqual({ eventId: "event-9", calendarId: "cal-work" });
  expect(created).toEqual([]);
});

it("takes focus, keeps Tab inside, closes on Escape and returns focus to the opener", async () => {
  const { api } = calendarApi();
  promiseScreen(api);
  const opener = (await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!;
  opener.focus();
  fireEvent.click(opener);
  const dialogEl = await screen.findByRole("dialog", { name: en.calendarDraftTitle });
  expect(dialogEl.contains(document.activeElement)).toBe(true);
  await within(dialogEl).findByLabelText(en.calendarDraftStart);
  const close = within(dialogEl).getByRole("button", { name: en.closeSheet });
  fireEvent.keyDown(document.activeElement!, { key: "Tab", shiftKey: true });
  const last = document.activeElement;
  expect(dialogEl.contains(last)).toBe(true);
  fireEvent.keyDown(last!, { key: "Tab" });
  expect(document.activeElement).toBe(close);
  // Escape where focus is closes the form and hands focus back.
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog", { name: en.calendarDraftTitle })).toBeNull());
  expect(document.activeElement).toBe(opener);
});

it("keeps the form open on a select's first Escape and picks a zone from the long list", async () => {
  const { api } = calendarApi();
  promiseScreen(api);
  const dialog = await openFirstPromise();
  fillTimes(dialog);
  openSelect(en.calendarDraftCalendar, dialog);
  const list = screen.getByRole("listbox");
  // The list renders outside the form, so its Escape must not reach the form's window listener.
  expect(screen.getByRole("dialog", { name: en.calendarDraftTitle }).contains(list)).toBe(false);
  fireEvent.keyDown(list, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  expect(screen.getByRole("dialog", { name: en.calendarDraftTitle })).toBeTruthy();
  // The IANA list has more than 300 zones, so React Aria keeps the value in a hidden input.
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone === "Pacific/Chatham" ? "America/Lima" : "Pacific/Chatham";
  pickOption(en.calendarDraftTimeZone, zone, dialog);
  expect(selectValue(selectTrigger(en.calendarDraftTimeZone, dialog))).toBe(zone);
  expect(dialog.getByTestId("calendar-review").textContent).toContain(zone);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog", { name: en.calendarDraftTitle })).toBeNull());
});

it("opens a new form for another promise's request, so its receipt is filed under the event it wrote", async () => {
  const { api, created } = calendarApi({}, [{ status: "created", eventId: "event-D", calendarId: "cal-home" }]);
  promiseScreen(api);
  const buttons = await screen.findAllByRole("button", { name: en.meetingAddCalendar });
  fireEvent.click(buttons[0]!);
  await screen.findByRole("dialog", { name: en.calendarDraftTitle });
  fireEvent.click(buttons[buttons.length - 1]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  await waitFor(() => expect((dialog.getByLabelText(en.calendarDraftEventTitle) as HTMLInputElement).value).toBe("기술 지원 범위 조사"));
  await dialog.findByLabelText(en.calendarDraftStart);
  fireEvent.change(dialog.getByLabelText(en.calendarDraftDate), { target: { value: "2026-12-15" } });
  fillTimes(dialog);
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Home")));
  expect(created[0]).toMatchObject({ title: "기술 지원 범위 조사", subject: promiseD });
  expect(readCalendarReceipt(promiseA)).toBeNull();
  expect(readCalendarReceipt(promiseD)).toEqual({ eventId: "event-D", calendarId: "cal-home" });
});

it("requires a calendar choice when several are writable and picks the only one", async () => {
  const { api } = calendarApi();
  const { view } = promiseScreen(api);
  const dialog = await openFirstPromise();
  fireEvent.change(dialog.getByLabelText(en.calendarDraftStart), { target: { value: "14:00" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEnd), { target: { value: "15:00" } });
  expect(selectValue(selectTrigger(en.calendarDraftCalendar, dialog))).toBe("");
  expect(selectTrigger(en.calendarDraftCalendar, dialog).textContent).toBe(en.choose);
  expect((dialog.getByRole("button", { name: en.calendarDraftConfirm }) as HTMLButtonElement).disabled).toBe(true);
  expect(dialog.getByText(en.calendarDraftIncomplete)).toBeTruthy();
  view.unmount();
  const single = calendarApi({ calendars: vi.fn<CalendarEventApi["calendars"]>(async () => ({ authorization: "fullAccess", calendars: [{ id: "cal-home", title: "Home" }] })) });
  promiseScreen(single.api);
  const only = await openFirstPromise();
  expect(selectValue(selectTrigger(en.calendarDraftCalendar, only))).toBe("cal-home");
});

it("asks for calendar access explicitly when the Mac has not granted it", async () => {
  const { api } = calendarApi({
    grantAccess: vi.fn<CalendarEventApi["grantAccess"]>(async () => ({ authorization: "fullAccess" })),
  });
  let calls = 0;
  api.calendars = vi.fn<CalendarEventApi["calendars"]>(async () => {
    calls += 1;
    return calls === 1
      ? { authorization: "notDetermined", calendars: [] as { id: string; title: string }[] }
      : { authorization: "fullAccess", calendars: [{ id: "cal-home", title: "Home" }] };
  });
  promiseScreen(api);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingAddCalendar }))[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  expect(await dialog.findByText(en.calendarDraftAskAccess)).toBeTruthy();
  expect(dialog.queryByTestId("calendar-review")).toBeNull();
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftGrant }));
  await waitFor(() => expect(selectTrigger(en.calendarDraftCalendar, dialog)).toBeTruthy());
  expect(api.grantAccess).toHaveBeenCalledTimes(1);
});

it("opens from the /calendar chat command without sending a message", async () => {
  const { api, created } = calendarApi({}, [{ status: "created", eventId: "event-1", calendarId: "cal-home" }]);
  const send = vi.fn();
  const session = { id: "p", title: "Review", createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [{ id: "p-m", role: "assistant", markdown: "Body", createdAt: "2026-11-30T09:01:00Z" }] };
  localStorage.removeItem("arca:lastSpot");
  render(<App data={fixtureData({ calendarEvents: api, sendChatMessage: send,
    listChatThreads: async () => [session] as never, readChatThread: async () => session as never })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Review" }));
  await screen.findByRole("article");
  const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: en.talkToArca });
  input.value = "/calendar";
  input.setSelectionRange(input.value.length, input.value.length);
  fireEvent.input(input);
  // The row's accessible name carries its description, so match on the command text.
  const options = await screen.findAllByRole("option");
  expect(options).toHaveLength(1);
  expect(options[0]!.textContent).toContain("/calendar");
  fireEvent.click(options[0]!);
  const dialog = within(await screen.findByRole("dialog", { name: en.calendarDraftTitle }));
  // Nothing is guessed: an empty title and no date.
  expect((dialog.getByLabelText(en.calendarDraftEventTitle) as HTMLInputElement).value).toBe("");
  expect((dialog.getByLabelText(en.calendarDraftDate) as HTMLInputElement).value).toBe("");
  expect(send).not.toHaveBeenCalled();
  // Two writable calendars: neither is picked for the person.
  expect(selectValue(selectTrigger(en.calendarDraftCalendar, dialog))).toBe("");
  pickOption(en.calendarDraftCalendar, "Home", dialog);
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEventTitle), { target: { value: "Design review" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftDate), { target: { value: "2026-12-15" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftStart), { target: { value: "10:00" } });
  fireEvent.change(dialog.getByLabelText(en.calendarDraftEnd), { target: { value: "11:00" } });
  fireEvent.click(dialog.getByRole("button", { name: en.calendarDraftConfirm }));
  await dialog.findByText(new RegExp(en.calendarDraftCreated.replace("{calendar}", "Home")));
  expect(created[0]).toMatchObject({ title: "Design review", date: "2026-12-15", timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone });
  expect(send).not.toHaveBeenCalled();
});

it("draft helpers keep the review exact and the gate strict", () => {
  const draft = { ...emptyDraft(), title: "Standup", date: "2026-12-11", startTime: "09:00", endTime: "09:30", calendarId: "cal-1" };
  expect(draftProblem(draft)).toBeNull();
  expect(draftProblem({ ...draft, endTime: "09:00" })).toBe("order");
  expect(draftProblem({ ...draft, allDay: true, startTime: null, endTime: null })).toBeNull();
  expect(draftProblem({ ...draft, calendarId: null })).toBe("calendar");
  expect(isDate("2026-02-30")).toBe(false);
  expect(isDate("2026-02-28")).toBe(true);
  const fromPromise = draftFromPromise({ who: "me", what: "Send the recap", due: "2026-12-24", segment: 0, beneficiary: null });
  expect(fromPromise).toMatchObject({ title: "Send the recap", date: "2026-12-24", startTime: null, endTime: null, allDay: false });
  expect(draftFromPromise({ who: "me", what: "x", due: "soon", segment: 0, beneficiary: null }).date).toBe("");
  expect(draftReview(draft, "Home", "en")).toContain("Home · Standup");
  expect(draftReview(draft, null, "ko")).toContain("09:00");
});
