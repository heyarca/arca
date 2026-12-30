import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { copyRecordingNotes, copyRecordingTranscript, recordingExport } from "../data/recordingTools";
import type { LocalMeeting, LocalMeetings, MeetingRow } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";

const labels = { untitled: "Untitled recording", summary: "Summary", decisions: "Decisions", promises: "Promises", mic: "Microphone", system: "Computer audio", mixed: "Speaker", numbered: "Speaker {number}", uncertain: "{name} (uncertain)" };
const meeting: LocalMeeting = {
  id: "one", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
  segments: [
    { startMs: 62_700, endMs: 64_000, text: "Third", channel: "systemAudio", speaker: "Mina" },
    { startMs: 0, endMs: 100, text: "   ", channel: "mic" },
    { startMs: 250, endMs: 2_200, text: "First", channel: "microphone" },
    { startMs: 3_000, endMs: 4_000, text: "Second", channel: "system" },
  ],
  notes: { title: "Project Cedar", tldr: "**Ready** for [review](https://example.com/).", decisions: ["Ship Tuesday"],
    promises: [{ who: "Alex", what: "Send the report", due: "Dec 6", segment: 3, beneficiary: null }],
    topics: [{ title: "Context", body: "The client agreed." }] },
  durationMs: 64_000, transcriptionMs: 0, notesMs: 0, error: null,
};
const blank: LocalMeeting = { ...meeting, id: "two", segments: [meeting.segments[1]!], notes: { ...meeting.notes!, title: "No saved content", tldr: " ", decisions: [], promises: [], topics: [] } };
const row = (m: LocalMeeting): MeetingRow => ({ id: m.id, title: m.notes?.title ?? null, tldr: null, createdAt: m.createdAt, phase: m.phase, provider: null, model: null });

function mount(m: LocalMeeting = meeting, other: LocalMeeting = blank, actions = false) {
  // Includes a stale old row in every poll, including search. Keep it hidden after a confirmed delete.
  const library = vi.fn(async () => [row(m), row(other)]);
  const detail = vi.fn(async (id: string) => ({ meeting: id === m.id ? m : other, downloaded: 0, total: 0, actionRevision: "note-v1", noteModel: null, canResummarize: id === m.id }));
  const copy = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);
  const save = vi.fn<NonNullable<LocalMeetings["saveTranscript"]>>().mockResolvedValue("saved");
  const remove = vi.fn<NonNullable<LocalMeetings["deleteRecording"]>>().mockResolvedValue("deleted");
  const recordingText = vi.fn(async (id: string) => id === m.id ? m : other);
  const shareText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue();
  const resummarize = vi.fn<NonNullable<LocalMeetings["resummarize"]>>().mockResolvedValue(true);
  const conversation = { read: vi.fn<NonNullable<LocalMeetings["conversation"]>["read"]>().mockResolvedValue({ turns: [] }), ask: vi.fn() };
  const api = { library, detail, recordingText, saveTranscript: save, deleteRecording: remove, list: vi.fn(), import: vi.fn(), retry: vi.fn(),
    automatic: vi.fn(), setAutomatic: vi.fn(), ...(actions && { resummarize, conversation }) } satisfies LocalMeetings;
  render(<LocalLibrary api={api} data={{ copyMarkdownCode: copy, openMarkdownLink: vi.fn(), shareText: actions ? shareText : undefined }} chrome={null} query="" />);
  return { copy, save, remove, recordingText, shareText, resummarize, conversation };
}

it("renders nonempty turns in stable chronological order, with speaker labels, and distinct saved formats", () => {
  const copy = copyRecordingTranscript(meeting, labels);
  expect(copy).toBe("# Project Cedar\n\n**Microphone**: First\n**Computer audio**: Second\n**Mina**: Third");
  expect(recordingExport(meeting, labels, "en", "md")?.text).toContain("**Microphone** _(00:00:00)_: First\n\n**Computer audio** _(00:00:03)_: Second\n\n**Mina** _(00:01:03)_: Third");
  expect(recordingExport(meeting, labels, "en", "txt")?.text).toContain("Microphone (00:00:00): First\nComputer audio (00:00:03): Second\nMina (00:01:03): Third");
  expect(copyRecordingTranscript(blank, labels)).toBe("");
  expect(recordingExport(blank, labels, "en", "md")).toBeNull();
});

it("keeps unknown and mixed sources anonymous when copying or exporting", () => {
  const source = { ...meeting, segments: [
    { startMs: 0, endMs: 100, channel: null, text: "Imported voice" },
    { startMs: 100, endMs: 200, channel: "unknown", text: "Unknown input" },
    { startMs: 200, endMs: 300, channel: "mic", speakerNumber: 2, text: "Separated voice" },
    { startMs: 300, endMs: 400, channel: null, speakerNumber: 2, speakerUncertain: true, text: "Suggested voice" },
  ] };
  expect(copyRecordingTranscript(source, labels)).toContain("**Speaker**: Imported voice");
  const text = recordingExport(source, labels, "en", "txt")!.text;
  expect(text).toContain("Speaker (00:00:00): Unknown input");
  expect(text).toContain("Speaker 2 (00:00:00): Separated voice");
  expect(text).toContain("Speaker 2 (uncertain) (00:00:00): Suggested voice");
});

it("formats a full note for Markdown, plain text and Slack", () => {
  const md = copyRecordingNotes(meeting, labels, "en", "markdown");
  expect(md).toContain("## Summary\n**Ready** for [review](https://example.com/).\n\n## Decisions\n- Ship Tuesday\n\n## Promises\n- [ ] **Alex**: Send the report (Dec 6)\n\n## Context\nThe client agreed.");
  expect(copyRecordingNotes(meeting, labels, "en", "plain")).toContain("Summary\n\nReady for review (https://example.com/).");
  expect(copyRecordingNotes(meeting, labels, "en", "slack")).toContain("*Summary*\n\n*Ready* for <https://example.com/|review>.");
  expect(copyRecordingNotes(blank, labels, "en", "markdown")).toBe("");
});

it("copies a row without selecting it and disables copying blank content", async () => {
  const alternative = { ...meeting, id: blank.id, notes: { ...meeting.notes!, title: blank.notes!.title } };
  const { copy, recordingText } = mount(blank, { ...alternative, id: "other", notes: { ...alternative.notes!, title: "Other recording" } });
  const empty = await screen.findByRole("button", { name: /No saved content/ });
  const row = screen.getByRole("button", { name: /Other recording/ });
  fireEvent.contextMenu(empty);
  await waitFor(() => expect(recordingText).toHaveBeenCalledWith("two"));
  expect(screen.getByRole("menuitem", { name: "Copy transcript" }).getAttribute("aria-disabled")).toBe("true");
  fireEvent.keyDown(screen.getByRole("menuitem", { name: "Copy notes" }), { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(empty);
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  const copyFromRow = screen.getByRole("menuitem", { name: "Copy notes" });
  await waitFor(() => expect(copyFromRow.getAttribute("aria-disabled")).toBeNull());
  fireEvent.click(copyFromRow);
  expect(copy).toHaveBeenCalledWith(expect.stringContaining("# Other recording"));
  expect(row.getAttribute("aria-current")).toBe("false");
  expect(await screen.findByText("Copied", { exact: true })).toBeTruthy();
});

it("confirms or cancels the exact row deletion, preserves the row on rejection, and moves to remaining content after success", async () => {
  const { remove } = mount();
  const row = await screen.findByRole("button", { name: /Project Cedar/ });
  const dialog = () => {
    fireEvent.contextMenu(row);
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete recording" }));
    return within(screen.getByRole("dialog", { name: "Delete this recording?" }));
  };
  const cancel = dialog().getByRole("button", { name: "Cancel" });
  expect(document.activeElement).toBe(cancel);
  fireEvent.click(cancel);
  expect(remove).not.toHaveBeenCalled();
  remove.mockRejectedValueOnce({ message: "a recording operation is in progress" });
  fireEvent.click(dialog().getByRole("button", { name: "Delete recording" }));
  expect(await screen.findByText("A recording operation is in progress. Try again when it finishes.")).toBeTruthy();
  expect(row.isConnected).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Delete recording" }));
  expect(await screen.findByText("Recording deleted from this Mac.")).toBeTruthy();
  expect(remove).toHaveBeenLastCalledWith("one");
  expect(row.isConnected).toBe(false);
  expect(await screen.findByRole("heading", { name: "No saved content" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Transcript actions" })).toBeNull();
});

it("reports only actual copy and write results and treats save-dialog cancellation as neutral", async () => {
  const { copy, save } = mount();
  const select = async (action: string, menu = "Transcript actions") => {
    fireEvent.click(await screen.findByRole("button", { name: menu }));
    fireEvent.click(screen.getByRole("menuitem", { name: action }));
  };
  copy.mockRejectedValueOnce(new Error("denied"));
  await select("Copy as Markdown", "Note actions");
  expect(await screen.findByText("The clipboard is unavailable.")).toBeTruthy();
  fireEvent.click(screen.getByRole("tab", { name: "Transcript" }));
  save.mockResolvedValueOnce("cancelled");
  await select("Export as Markdown (.md)");
  await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({ format: "md", title: "Project Cedar" })));
  expect(screen.queryByText("Transcript saved.")).toBeNull();
  save.mockRejectedValueOnce(new Error("disk full"));
  await select("Export as text (.txt)");
  expect(await screen.findByText("Could not save the transcript.")).toBeTruthy();
  await select("Export as text (.txt)");
  expect(await screen.findByText("Transcript saved.")).toBeTruthy();
});

it("connects the selected recording header to chat, note sharing, and resummary", async () => {
  const { resummarize, shareText, conversation } = mount(meeting, blank, true);
  fireEvent.click(await screen.findByRole("button", { name: "Ask Arca about this" }));
  const chat = await screen.findByRole("dialog", { name: "Ask about this meeting" });
  expect(conversation.read).toHaveBeenCalledWith(meeting.id, expect.any(AbortSignal));
  expect(conversation.ask).not.toHaveBeenCalled();
  fireEvent.click(within(chat).getByRole("button", { name: "Close" }));
  fireEvent.click(screen.getByRole("button", { name: "Share notes" }));
  expect(shareText).toHaveBeenCalledWith(expect.stringContaining("Ready for review"));
  fireEvent.click(screen.getByRole("button", { name: "Note actions" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Summarize again" }));
  expect(resummarize).toHaveBeenCalledWith(meeting.id, { expectedRevision: "note-v1", expectedNoteModel: null });
  expect(await screen.findByText("Summary updated.")).toBeTruthy();
});
