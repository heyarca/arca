import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeAll, expect, it, vi } from "vitest";
import { MeetingChatButton, useMeetingResummarize } from "../components/MeetingActions";
import type { LocalDetail, LocalMeetings, MeetingChat, MeetingConversation } from "../data/localMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const detail: LocalDetail = {
  meeting: {
    id: "meeting-1", createdAt: 1, phase: "complete", provider: "codex", model: "fixture",
    segments: [{ startMs: 1, endMs: 2000, text: "We can ship Friday.", channel: "mic" }],
    notes: { title: "Synthetic release review", tldr: "Review the release.", topics: [], decisions: [], promises: [] },
    durationMs: 2000, transcriptionMs: 1, notesMs: 1, error: null,
  },
  canResummarize: true, actionRevision: "revision-a", noteModel: null, downloaded: 0, total: 0,
};
const common = { list: vi.fn(), detail: vi.fn(), import: vi.fn(), retry: vi.fn(), automatic: vi.fn(), setAutomatic: vi.fn() };

beforeAll(() => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
});

it("opens the meeting sheet without sending, then saves just one explicit question and restores it", async () => {
  let history: MeetingConversation = { turns: [] };
  let finish!: () => void;
  const read = vi.fn<MeetingChat["read"]>(async () => history);
  const ask = vi.fn<MeetingChat["ask"]>((_id, input) => new Promise((resolve) => {
    finish = () => { history = { turns: [{ id: input.id, question: input.question, answer: "We agreed to ship Friday." }] }; resolve(history); };
  }));
  const api = { ...common, conversation: { read, ask } };
  render(<MeetingChatButton api={api} data={fixtureData()} meeting={detail.meeting} />);
  const open = screen.getByRole("button", { name: en.meetingActionsAsk });
  expect(read).not.toHaveBeenCalled();
  fireEvent.click(open);
  const dialog = within(screen.getByRole("dialog", { name: en.meetingActionsChatTitle }));
  expect(await dialog.findByText(en.meetingActionsChatEmpty)).toBeTruthy();
  expect(ask).not.toHaveBeenCalled();
  const composer = dialog.getByRole("textbox", { name: en.meetingActionsChatTitle });
  const send = dialog.getByRole("button", { name: en.meetingActionsChatSend });
  fireEvent.change(composer, { target: { value: "When should we ship?" } });
  fireEvent.click(send);
  fireEvent.keyDown(composer, { key: "Enter" });
  expect(ask).toHaveBeenCalledExactlyOnceWith("meeting-1", { id: expect.any(String), after: null, question: "When should we ship?" });
  await act(async () => finish());
  expect(await dialog.findByText("We agreed to ship Friday.")).toBeTruthy();
  fireEvent.click(dialog.getByRole("button", { name: en.closeSheet }));
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(open);
  expect(await screen.findByText("We agreed to ship Friday.")).toBeTruthy();
  expect(ask).toHaveBeenCalledOnce();
});

it("keeps a failed question available for retry with the same turn ID", async () => {
  const read = vi.fn<MeetingChat["read"]>(async () => ({ turns: [] }));
  const ask = vi.fn<MeetingChat["ask"]>().mockRejectedValueOnce(new Error("offline")).mockResolvedValue({ turns: [] });
  render(<MeetingChatButton api={{ ...common, conversation: { read, ask } }} meeting={detail.meeting} data={fixtureData()} />);
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsAsk }));
  await screen.findByText(en.meetingActionsChatEmpty);
  const input = screen.getByRole("textbox");
  fireEvent.change(input, { target: { value: "Test question" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect((await screen.findByRole("alert")).textContent).toBe(en.meetingActionsChatSendFailed);
  expect((input as HTMLTextAreaElement).value).toBe("Test question");
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(ask).toHaveBeenCalledTimes(2));
  expect(ask.mock.calls[1]).toEqual(ask.mock.calls[0]);
});

function Summary({ api, value }: { api: LocalMeetings; value: LocalDetail }) {
  const { item, status } = useMeetingResummarize({ api, detail: value });
  return <>{item && <button disabled={item.disabled} onClick={item.onSelect}>{item.label}</button>}{status}</>;
}

it("warns that an unsuccessful gateway re-summary may already have been billed", async () => {
  const resummarize = vi.fn<NonNullable<LocalMeetings["resummarize"]>>().mockRejectedValue({
    message: "Could not generate notes through the selected local AI Gateway. Usage may have been billed.",
  });
  render(<Summary api={{ ...common, resummarize }} value={{ ...detail, noteModel: { provider: "gateway", model: "gpt", allowMetered: true } }} />);
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsSummarize }));
  expect((await screen.findByRole("alert")).textContent).toBe(en.meetingActionsGatewayFailed);
});

it("requires the saved transcript and revision, then sends only the chosen re-summary once", async () => {
  let finish!: (changed: boolean) => void;
  const resummarize = vi.fn<NonNullable<LocalMeetings["resummarize"]>>(() => new Promise((resolve) => { finish = resolve; }));
  const api = { ...common, resummarize };
  const { rerender } = render(<Summary api={api} value={{ ...detail, meeting: { ...detail.meeting, segments: [] } }} />);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: en.meetingActionsSummarize }).disabled).toBe(true);
  expect(resummarize).not.toHaveBeenCalled();
  rerender(<Summary api={api} value={detail} />);
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsSummarize }));
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsSummarizing }));
  expect(resummarize).toHaveBeenCalledExactlyOnceWith(detail.meeting.id, { expectedRevision: detail.actionRevision, expectedNoteModel: null });
  expect(screen.getByRole("status").textContent).toBe(en.meetingActionsSummarizing);
  await act(async () => finish(true));
  expect(screen.getByRole("status").textContent).toBe(en.meetingActionsSummarized);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: en.meetingActionsSummarize }).disabled).toBe(true);
  rerender(<Summary api={api} value={{ ...detail, actionRevision: "revision-b" }} />);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: en.meetingActionsSummarize }).disabled).toBe(false);
  expect(api.retry).not.toHaveBeenCalled();
});


it("allows Ask and a first summary on a failed meeting with a saved transcript", async () => {
  const failed = { ...detail, meeting: { ...detail.meeting, notes: null, phase: "failed" as const } };
  const read = vi.fn<MeetingChat["read"]>(async () => ({ turns: [] }));
  const ask = vi.fn<MeetingChat["ask"]>();
  const resummarize = vi.fn<NonNullable<LocalMeetings["resummarize"]>>().mockResolvedValue(true);
  const api = { ...common, resummarize, conversation: { read, ask } };
  render(<>
    <MeetingChatButton api={api} data={fixtureData()} meeting={failed.meeting} />
    <Summary api={api} value={failed} />
  </>);
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsAsk }));
  const dialog = within(screen.getByRole("dialog", { name: en.meetingActionsChatTitle }));
  await dialog.findByText(en.meetingActionsChatEmpty);
  expect(read).toHaveBeenCalledOnce();
  expect(ask).not.toHaveBeenCalled();
  expect(resummarize).not.toHaveBeenCalled();
  fireEvent.click(dialog.getByRole("button", { name: en.closeSheet }));
  fireEvent.click(screen.getByRole("button", { name: en.meetingActionsGenerate }));
  await screen.findByText(en.meetingActionsSummarized);
  expect(resummarize).toHaveBeenCalledExactlyOnceWith(failed.meeting.id, { expectedRevision: failed.actionRevision, expectedNoteModel: null });
  expect(api.retry).not.toHaveBeenCalled();
});
