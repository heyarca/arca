import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { canCalendar, canHandOff } from "../data/meetingHandoff";
import { catalogs } from "../strings/catalog";
import { meetingHandoffFixture } from "./meeting-handoff-fixture";

const en = catalogs.en;
function openMeeting(fixture: ReturnType<typeof meetingHandoffFixture>) {
  localStorage.setItem("arca:lastSpot", JSON.stringify({ place: "library" }));
  return render(<App data={fixture.data} harness={fixture.harness} />);
}

it("offers the owner and unassigned digital work, excluding another person and in-person work", async () => {
  const fx = meetingHandoffFixture();
  openMeeting(fx);
  await screen.findAllByRole("button", { name: en.meetingArcaIt });
  for (const [i, eligible] of [true, false, false, true].entries()) {
    const row = document.querySelector<HTMLElement>(`[data-note-ref="promise:${i}"]`)!;
    expect(Boolean(within(row).queryByRole("button", { name: en.meetingArcaIt }))).toBe(eligible);
  }
});

it("opens an editable contextual draft, requires confirmation, and reopens the same run after reload", async () => {
  const fx = meetingHandoffFixture();
  const create = vi.spyOn(fx.harness, "createRun");
  const view = openMeeting(fx);
  const [button] = await screen.findAllByRole("button", { name: en.meetingArcaIt });
  fireEvent.click(button!);
  const form = within(await screen.findByRole("region", { name: en.newRun }));
  const draft = form.getByRole<HTMLTextAreaElement>("textbox", { name: en.talkToArca });
  for (const text of [fx.notes.promises[0]!.what, "2026-12-11", fx.notes.title, fx.notes.tldr]) {
    expect(draft.value).toContain(text);
  }
  expect(create).not.toHaveBeenCalled();
  fireEvent.click(form.getByRole("button", { name: en.send }));
  expect((await form.findByRole("alert")).textContent).toBe(en.projectRequired);
  expect(create).not.toHaveBeenCalled();
  fireEvent.change(form.getByLabelText(en.project), { target: { value: "sample-project" } });
  const edited = draft.value + "\nInclude sources.";
  fireEvent.input(draft, { target: { value: edited } });
  create.mockRejectedValueOnce({ code: "unavailable", message: "" });
  fireEvent.click(form.getByRole("button", { name: en.send }));
  await form.findByText(en.errUnavailable);
  expect(draft.value).toBe(edited);
  fireEvent.click(form.getByRole("button", { name: en.send }));
  await waitFor(() => expect(fx.runs.size).toBe(1));
  expect(create.mock.calls[1]).toEqual(["sample-project", edited, create.mock.calls[0]![2]]);
  view.unmount();

  const run = [...fx.runs.values()][0]!;
  run.state = "succeeded";
  const getRun = vi.spyOn(fx.harness, "getRun");
  openMeeting(fx);
  const link = await screen.findByRole("button", { name: en.stateSucceeded });
  const promiseRow = link.closest<HTMLElement>('[data-note-ref^="promise:"]');
  expect(promiseRow).not.toBeNull();
  expect(within(promiseRow!).queryByRole("button", { name: en.meetingArcaIt })).toBeNull();
  getRun.mockClear();
  fireEvent.click(link);
  await waitFor(() => expect(getRun).toHaveBeenCalledWith(run.runId));
  expect(await screen.findByRole("article")).toBeTruthy();
  expect(create).toHaveBeenCalledTimes(2);
});

it("keeps the draft visible and explains when the bundled daemon lacks worker runs", async () => {
  const fx = meetingHandoffFixture();
  fx.harness.supportsRuns = false;
  openMeeting(fx);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingArcaIt }))[0]!);
  expect(await screen.findByText(en.meetingRunNeedsHarness)).toBeTruthy();
  expect(screen.getByRole("button", { name: en.send }).matches(":disabled")).toBe(true);
  expect(fx.runs.size).toBe(0);
});


it("recognizes owner names and aliases and leaves other people's or physical tasks in the notes", () => {
  const promise = meetingHandoffFixture().notes.promises[0]!;
  for (const [who, what, eligible] of [
    [" Me ", "Research pricing", true], ["", "Draft an email", true], ["rILEY", "Compare prices", true],
    // Same owner rule as iOS: an owner set up as just "Riley" is "Riley Chen" too.
    ["Riley Chen", "Review the notes", true], ["Jordan Chen", "Review the notes", false],
    ["Riley님", "Review the notes", false], ["Rileys", "Review the notes", false],
    ["owner", "Attend the planning meeting", false],
    ["I", "Visit the office to review the proposal", false], ["unassigned", "Have lunch", false],
  ] as const) {
    expect(canHandOff({ ...promise, who, what }, "Riley")).toBe(eligible);
  }
  const korean = { ...promise, what: "회의록 초안 작성" };
  for (const who of ["민성님", "민성 대표", "민성, 지현", "민성"]) expect(canHandOff({ ...korean, who }, "박민성")).toBe(true);
  for (const who of ["민", "김민성", "지현"]) expect(canHandOff({ ...korean, who }, "박민성")).toBe(false);
  expect(canCalendar({ ...korean, who: "민성 팀장님", what: "Visit the office" }, "박민성")).toBe(true);
  expect(canCalendar({ ...korean, who: "미정" }, "박민성")).toBe(true);
});

it("detaches the promise when the user starts an unrelated run", async () => {
  const fx = meetingHandoffFixture();
  const view = openMeeting(fx);
  fireEvent.click((await screen.findAllByRole("button", { name: en.meetingArcaIt }))[0]!);
  await screen.findByRole("region", { name: en.newRun });
  fireEvent.click(screen.getByRole("button", { name: en.newRun }));
  const form = within(screen.getByRole("region", { name: en.newRun }));
  const draft = form.getByRole<HTMLTextAreaElement>("textbox", { name: en.talkToArca });
  expect(draft.value).toBe("");
  fireEvent.change(form.getByLabelText(en.project), { target: { value: "different-project" } });
  fireEvent.input(draft, { target: { value: "A separate task" } });
  fireEvent.click(form.getByRole("button", { name: en.send }));
  await waitFor(() => expect(fx.runs.size).toBe(1));
  view.unmount();
  openMeeting(fx);
  await waitFor(() => expect(screen.getAllByRole("button", { name: en.meetingArcaIt })).toHaveLength(2));
});
