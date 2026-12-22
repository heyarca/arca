import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatThread, DesktopData } from "../data/contract";
import { canCalendar, canHandOff } from "../data/meetingHandoff";
import { catalogs } from "../strings/catalog";
import { meetingHandoffFixture } from "./meeting-handoff-fixture";

const en = catalogs.en;
function openMeeting(fixture: ReturnType<typeof meetingHandoffFixture>) {
  localStorage.setItem("arca:lastSpot", JSON.stringify({ place: "library" }));
  return render(<App data={fixture.data} />);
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

const at = "2026-12-07T01:00:00Z";
const chat = (id: string, title: string): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }] });
const composer = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: en.talkToArca });
const arcaIt = async () => fireEvent.click((await screen.findAllByRole("button", { name: en.meetingArcaIt }))[0]!);

it("puts the task in the main chat as an unsent draft, under what is already typed there", async () => {
  const send = vi.fn();
  const fx = meetingHandoffFixture({ listChatThreads: async () => [chat("side", "Weekend plan"), chat("main", "Main control")], sendChatMessage: send });
  openMeeting(fx);
  fireEvent.click(await screen.findByRole("button", { name: "Main control" }));
  await screen.findByText("Body of Main control");
  fireEvent.input(composer(), { target: { value: "Half a thought" } });
  fireEvent.click(within(screen.getByRole("navigation", { name: en.primaryNavigation })).getByRole("button", { name: en.memory }));
  fireEvent.click(await screen.findByRole("button", { name: en.recordings }));
  await arcaIt();
  expect(await screen.findByText("Body of Main control")).toBeTruthy();
  await waitFor(() => expect(composer().value.startsWith("Half a thought\n\n")).toBe(true));
  for (const text of [fx.notes.promises[0]!.what, `${en.meetingTaskDue} 2026-12-11`, `${en.meetingTaskSource} ${fx.notes.title}`, fx.notes.tldr]) {
    expect(composer().value).toContain(text);
  }
  expect(send).not.toHaveBeenCalled();
});

it("starts the main chat when there is none yet: the first message sent from the draft makes it", async () => {
  const send = vi.fn<DesktopData["sendChatMessage"]>(async () => ({ id: "r", role: "assistant", markdown: "On it.", createdAt: at }));
  const fx = meetingHandoffFixture({ createChatThread: async () => ({ ...chat("made", "Compare plans"), messages: [] }), sendChatMessage: send });
  openMeeting(fx);
  await arcaIt();
  await waitFor(() => expect(composer().value).toContain(fx.notes.promises[0]!.what));
  expect(send).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: en.send }));
  await waitFor(() => expect(send).toHaveBeenCalledOnce());
  expect(send.mock.calls[0]!.slice(0, 2)).toEqual(["made", expect.stringContaining(fx.notes.promises[0]!.what)]);
  expect(JSON.parse(localStorage.getItem("arcaSidebarPrefs")!).mainThread).toBe("made");
});

it("waits for the chat list instead of starting a second main chat", async () => {
  let listed!: (threads: ChatThread[]) => void;
  const fx = meetingHandoffFixture({ listChatThreads: () => new Promise((resolve) => { listed = resolve; }), readChatThread: async (id) => chat(id, "Main control") });
  localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main" }));
  render(<App data={fx.data} />);
  await screen.findByText("서진");
  fireEvent.click(within(screen.getByRole("navigation", { name: en.primaryNavigation })).getByRole("button", { name: en.memory }));
  fireEvent.click(await screen.findByRole("button", { name: en.recordings }));
  await arcaIt();
  await act(async () => listed([chat("main", "Main control")]));
  expect(await screen.findByText("Body of Main control")).toBeTruthy();
  await waitFor(() => expect(composer().value).toContain(fx.notes.promises[0]!.what));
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
