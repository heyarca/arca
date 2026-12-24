import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { LocalDetail, LocalMeetings } from "../data/localMeetings";
import en from "../strings/en.json";
import { ownershipFixture } from "./ownership-fixture";

const voice = { speakerId: "voice-2", number: 2, segment: 0, quote: "I can compare the two plans by Friday.", candidates: ["Noah"] };

function setup(change: (detail: LocalDetail) => LocalDetail) {
  const { data, api, notes } = ownershipFixture();
  const detail = api.detail;
  const state = { change };
  api.detail = async id => state.change(await detail(id));
  const answerVoice = vi.fn<NonNullable<LocalMeetings["answerVoice"]>>(async () => { state.change = d => d; return true; });
  const choosePromiseSide = vi.fn<NonNullable<LocalMeetings["choosePromiseSide"]>>(async () => true);
  Object.assign(api, { answerVoice, choosePromiseSide });
  render(<App data={data} />);
  return { answerVoice, choosePromiseSide, notes };
}
const speakers = { revision: "r1", turns: [], editable: true, resplit: "ready" } as unknown as LocalDetail["speakers"];
const asked = (d: LocalDetail): LocalDetail => ({ ...d, speakers, voiceQuestion: voice });

it("asks who one voice was before asking whose each item is", async () => {
  const { answerVoice } = setup(asked);
  const card = within(await screen.findByRole("region", { name: "Who is Speaker 2?" }));
  expect(screen.queryByRole("region", { name: en.ownershipQuestion })).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Noah" }));
  expect(answerVoice).toHaveBeenCalledExactlyOnceWith("sample-meeting", { answer: "named", revision: "r1", speakerId: "voice-2", name: "Noah" });
  await screen.findByRole("region", { name: en.ownershipQuestion });
  expect(screen.queryByText("Who is Speaker 2?")).toBeNull();
});

it.each([
  [en.voiceQuestionMe, { answer: "me", revision: "r1", speakerId: "voice-2" }],
  [en.voiceQuestionUnknown, { answer: "unknown", revision: "r1", speakerId: "voice-2" }],
])("sends %s", async (label, input) => {
  const { answerVoice } = setup(asked);
  fireEvent.click(await screen.findByRole("button", { name: label }));
  expect(answerVoice).toHaveBeenCalledExactlyOnceWith("sample-meeting", input);
});

it("takes a typed name, and keeps the question when saving fails", async () => {
  const { answerVoice } = setup(asked);
  answerVoice.mockImplementation(async () => { throw Error("offline"); });
  fireEvent.click(await screen.findByRole("button", { name: en.voiceQuestionType }));
  fireEvent.change(screen.getByRole("textbox", { name: en.voiceQuestionName }), { target: { value: " Jisu " } });
  fireEvent.click(screen.getByRole("button", { name: en.ownershipSave }));
  expect(answerVoice).toHaveBeenCalledWith("sample-meeting", { answer: "named", revision: "r1", speakerId: "voice-2", name: "Jisu" });
  expect((await screen.findByRole("alert")).textContent).toBe(en.ownershipFailed);
  expect(screen.getByText("Who is Speaker 2?")).toBeTruthy();
});

const head = { seq: 1, status: "open", dueAt: null, dueLocalDate: null, dueTimezone: null };
const guest = (name: string, email: string | null, personId: string | null) => ({ name, email, source: "transcript" as const, personId });
function owed(participants: ReturnType<typeof guest>[], reverse = false) {
  return (d: LocalDetail): LocalDetail => {
    const promises = d.meeting.notes!.promises.map((p, i) => ({ ...p, unclearWhose: false, ownerConfirmed: true,
      to: i ? null : { id: "j", name: "Noah", me: false } }));
    return { ...d, ownership: [], promiseStates: { "task-0": head, "task-1": head },
      meeting: { ...d.meeting, participants, notes: { ...d.meeting.notes!, promises: reverse ? promises.reverse() : promises } } };
  };
}
const openEditor = async () => {
  fireEvent.click(await screen.findByRole("button", { name: `${en.meetingToEdit}: → Noah` }));
  return within(screen.getByRole("dialog", { name: en.meetingToEdit, hidden: true }));
};

it("shows who a to-do is owed to and lets the owner choose between two people with one name", async () => {
  const { choosePromiseSide } = setup(owed([guest("Alex", "a@example.com", "alex-a"), guest("Alex", "b@example.com", "alex-b"), guest("Alex", "c@example.com", null), guest("Jisu", null, null)]));
  const dialog = await openEditor();
  expect(dialog.queryByText(en.me)).toBeNull();
  expect(dialog.getByText("Jisu")).toBeTruthy();
  expect(dialog.queryByText("Alex (c@example.com)")).toBeNull();
  fireEvent.click(dialog.getByText("Alex (b@example.com)"));
  await waitFor(() => expect(choosePromiseSide).toHaveBeenCalledExactlyOnceWith("sample-meeting",
    { receipt: "task-0", editId: expect.any(String), expected: "j", to: "person", personId: "alex-b" }));
});

it("keeps the editor open when nothing was saved", async () => {
  const { choosePromiseSide } = setup(owed([guest("Jisu", null, null)]));
  choosePromiseSide.mockResolvedValue(false);
  const dialog = await openEditor();
  fireEvent.click(dialog.getByText("Jisu"));
  expect((await dialog.findByText(en.ownershipFailed)).textContent).toBe(en.ownershipFailed);
});

it("saves the to-do it was opened for after the list changed its order", async () => {
  const { data, api } = ownershipFixture();
  const detail = api.detail;
  let change = owed([]);
  // Drawing the diagram makes the open meeting read itself again.
  api.detail = async id => ({ ...change(await detail(id)), drawing: true });
  const answer = vi.fn<NonNullable<LocalMeetings["choosePromiseSide"]>>(async () => true);
  api.choosePromiseSide = answer;
  render(<App data={data} />);
  const dialog = await openEditor();
  fireEvent.change(dialog.getByRole("textbox", { hidden: true }), { target: { value: "Sora" } });
  change = d => {
    const next = owed([], true)(d);
    next.meeting.notes!.promises[1]!.to = { id: "k", name: "Kai", me: false };
    return next;
  };
  await waitFor(() => expect(document.querySelectorAll(".meeting-todo-row")[1]!.textContent).toContain("Kai"), { timeout: 4000 });
  fireEvent.click(dialog.getByText(en.meetingSpeakerSave));
  await waitFor(() => expect(answer).toHaveBeenCalledOnce());
  expect(answer.mock.calls[0]![1]).toMatchObject({ receipt: "task-0", expected: "j", to: "named", personName: "Sora" });
});
