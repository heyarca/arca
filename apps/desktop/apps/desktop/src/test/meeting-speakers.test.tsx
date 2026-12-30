import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { LocalMeeting, LocalMeetings, MeetingSpeaker, MeetingSpeakers } from "../data/localMeetings";
import { LocalLibrary } from "../screens/LocalMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const meeting: LocalMeeting = {
  id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "transcriptReady", provider: null, model: null,
  segments: [
    { startMs: 0, endMs: 2000, text: "First sentence.", channel: "mic" },
    { startMs: 2000, endMs: 3500, text: "Second sentence.", channel: "system" },
  ],
  durationMs: 3500, transcriptionMs: 0, notesMs: 0, error: null, notes: null,
};
const turns: [MeetingSpeaker, MeetingSpeaker] = [
  { id: "source:mic", name: null, edited: false, fallback: "microphone", number: null },
  { id: "source:system", name: null, edited: false, fallback: "system", number: null },
];

function mount(api: LocalMeetings) {
  return render(<LocalLibrary data={fixtureData()} api={api} chrome={null} query="" />);
}
function makeApi(speakers: MeetingSpeakers): LocalMeetings {
  return {
    list: vi.fn(),
    library: vi.fn().mockResolvedValue([{ ...meeting, title: "Roadmap", tldr: null }]),
    detail: vi.fn(async () => ({ meeting, speakers: { ...speakers }, downloaded: 0, total: 0 })),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    renameSpeaker: vi.fn(async (_id, _revision, speakerId, name, mine) => {
      speakers.turns = speakers.turns.map((speaker) => speaker.id === speakerId ? { ...speaker, name: mine ? "Me" : name, edited: true } : speaker);
      speakers.revision = "v2";
      return speakers;
    }),
    resplitSpeakers: vi.fn().mockResolvedValue({ status: "noVoices" }),
  };
}

beforeEach(() => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
});

it("renames one identity without changing the text or conflating the other track", async () => {
  const api = makeApi({ turns, revision: "v1", editable: true, resplit: "noAudio" });
  mount(api);
  fireEvent.click(await screen.findByRole("tab", { name: en.transcript }));
  expect(screen.queryByRole("button", { name: en.meetingSpeakerRedo })).toBeNull();
  // Why it cannot be done stands with the item itself, not above the transcript.
  expect(screen.queryByText(en.meetingSpeakerNoAudio)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: en.recordingToolsNoteActions }));
  const redo = screen.getByRole("menuitem", { name: en.meetingSpeakerRedo, description: en.meetingSpeakerNoAudio });
  expect(redo.getAttribute("aria-disabled")).toBe("true");
  fireEvent.keyDown(redo, { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: "Edit speaker: Microphone" }));
  const dialog = await screen.findByRole("dialog", { name: en.meetingSpeakerEditTitle });
  fireEvent.change(within(dialog).getByRole("textbox", { name: en.meetingSpeakerName }), { target: { value: "Rae" } });
  fireEvent.click(within(dialog).getByRole("button", { name: en.meetingSpeakerSave }));
  expect(await screen.findByRole("button", { name: "Edit speaker: Rae" })).toBeTruthy();
  expect(api.renameSpeaker).toHaveBeenCalledWith("m1", "v1", "source:mic", "Rae");
  expect(screen.getByRole("button", { name: "Edit speaker: Computer audio" })).toBeTruthy();
  expect(screen.getByText("First sentence.")).toBeTruthy();
  expect(screen.getByText("Second sentence.")).toBeTruthy();
});

it("reports no matched voices without claiming a split or changing identities", async () => {
  const api = makeApi({ turns, revision: "v1", editable: true, resplit: "ready" });
  mount(api);
  fireEvent.click(await screen.findByRole("tab", { name: en.transcript }));
  fireEvent.click(screen.getByRole("button", { name: en.meetingSpeakerRedo }));
  expect(await screen.findByText(en.meetingSpeakerNoVoices)).toBeTruthy();
  expect(api.resplitSpeakers).toHaveBeenCalledWith("m1", "v1");
  expect(screen.getByRole("button", { name: "Edit speaker: Microphone" })).toBeTruthy();
});

it("marks a separated voice as mine without using the typed name", async () => {
  const voice: MeetingSpeaker = { id: "voice:1", name: "태성", edited: true, fallback: "numbered", number: 1 };
  const api = makeApi({ turns: [voice, turns[1]], revision: "v1", editable: true, resplit: "ready" });
  mount(api);
  fireEvent.click(await screen.findByRole("tab", { name: en.transcript }));
  fireEvent.click(screen.getByRole("button", { name: "Edit speaker: 태성" }));
  const dialog = await screen.findByRole("dialog", { name: en.meetingSpeakerEditTitle });
  fireEvent.click(within(dialog).getByRole("button", { name: en.meetingSpeakerMine }));
  expect(api.renameSpeaker).toHaveBeenCalledWith("m1", "v1", "voice:1", "", true);
  expect(await screen.findByRole("button", { name: "Edit speaker: Me" })).toBeTruthy();
});

it("names only the uncertain line and can put it back", async () => {
  const voice: MeetingSpeaker = { id: "voice:1", name: "Alex", edited: true, fallback: "numbered", number: 1 };
  const guess: MeetingSpeaker = { ...turns[1], name: "Alex", number: 1, uncertain: true };
  const speakers: MeetingSpeakers = { turns: [voice, guess], revision: "v1", editable: true, resplit: "ready" };
  const api = makeApi(speakers);
  api.correctSpeakerLine = vi.fn(async (_id, _revision, _segment, _speakerId, name) => {
    speakers.turns = [voice, name === null ? guess
      : { id: "turn:1", name, edited: false, fallback: "mixed", number: null, correctedFrom: { number: null } }];
    speakers.revision += "+";
  });
  mount(api);
  fireEvent.click(await screen.findByRole("tab", { name: en.transcript }));
  fireEvent.click(screen.getByRole("button", { name: "Edit speaker: Alex (uncertain)" }));
  let dialog = await screen.findByRole("dialog", { name: en.meetingSpeakerEditTitle });
  expect(within(dialog).getByText(en.meetingSpeakerLineOnly)).toBeTruthy();
  expect(within(dialog).queryByRole("button", { name: en.meetingSpeakerReset })).toBeNull();
  fireEvent.change(within(dialog).getByRole("textbox", { name: en.meetingSpeakerName }), { target: { value: "Rae" } });
  fireEvent.click(within(dialog).getByRole("button", { name: en.meetingSpeakerSave }));
  fireEvent.click(await screen.findByRole("button", { name: "Edit speaker: Rae" }));
  expect(api.correctSpeakerLine).toHaveBeenCalledWith("m1", "v1", 1, "source:system", "Rae");
  // One confirmed voice: a line named by hand is not counted as another speaker.
  expect(screen.getByText(en.libraryUiSpeakerCountOne.replace("{count}", "1"))).toBeTruthy();
  dialog = await screen.findByRole("dialog", { name: en.meetingSpeakerEditTitle });
  fireEvent.click(within(dialog).getByRole("button", { name: en.meetingSpeakerReset }));
  expect(await screen.findByRole("button", { name: "Edit speaker: Alex (uncertain)" })).toBeTruthy();
  expect(api.correctSpeakerLine).toHaveBeenLastCalledWith("m1", "v1+", 1, "turn:1", null);
  expect(api.renameSpeaker).not.toHaveBeenCalled();
});
