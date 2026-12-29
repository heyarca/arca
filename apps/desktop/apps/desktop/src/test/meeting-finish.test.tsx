import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { LocalLibrary, MeetingPreferences } from "../screens/LocalMeetings";
import type { LocalDetail, LocalMeeting, LocalMeetings } from "../data/localMeetings";
import { takeSettingsSection } from "../data/settingsNav";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";
import { openSelect, pickOption, selectTrigger, selectValue } from "./select";

const en = catalogs.en;

function open(change: Partial<LocalMeeting>, extra: Partial<LocalMeetings> = {}) {
  const meeting: LocalMeeting = {
    id: "m", createdAt: 1, phase: "transcriptReady", provider: null, model: null, error: null, notes: null,
    segments: [{ startMs: 0, endMs: 900, text: "Synthetic transcript", channel: "mic" }],
    durationMs: 900_000, transcriptionMs: 1, notesMs: 0, ...change,
  };
  const detail: LocalDetail = { meeting, downloaded: 0, total: 0, actionRevision: "r", canResummarize: true, noteModel: null };
  const api = {
    list: vi.fn(async () => ({ meetings: [{ ...meeting, title: null, tldr: null }], promises: [] })),
    detail: vi.fn(async () => detail), import: vi.fn(), retry: vi.fn(async () => "m"),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (on: boolean) => on), ...extra,
  } satisfies LocalMeetings;
  render(<LocalLibrary api={api} data={fixtureData()} chrome={null} query="" />);
  return api;
}

it.each([
  ["connectAi", "Connect an AI subscription to write notes from this transcript.", en.meetingNotesNeedAi, en.meetingNotesConnect, "providers"],
  ["chooseModel", "The selected meeting model is not ready. Check its account in Settings and try again.", en.meetingActionsRouteUnavailable, en.meetingNotesChooseModel, "recording"],
] as const)("a transcript waiting for notes offers %s and is not a failure", async (nextStep, error, copy, action, section) => {
  const opened = vi.fn();
  window.addEventListener("arca:provider-settings", opened);
  const api = open({ nextStep, error });
  await userEvent.click(await screen.findByRole("button", { name: action }));
  window.removeEventListener("arca:provider-settings", opened);
  expect(opened).toHaveBeenCalledOnce();
  expect(takeSettingsSection()).toBe(section);
  expect(screen.getByText(copy)).toBeTruthy();
  expect(screen.queryByText(en.meetingFailed)).toBeNull();
  expect(screen.queryByText(en.meetingAutomaticOff)).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: en.meetingActionsGenerate }));
  expect(api.retry).toHaveBeenCalledExactlyOnceWith("m", { expectedRevision: "r", expectedNoteModel: null });
});

it("a recording an older version left as failed offers to try the notes again", async () => {
  const api = open({ nextStep: "tryAgain", error: "Select a signed-in subscription or explicitly choose a usage-billed model" });
  await userEvent.click(await screen.findByRole("button", { name: en.meetingRetry }));
  expect(screen.getByText(en.meetingNotesWaiting)).toBeTruthy();
  expect(screen.queryByRole("button", { name: en.meetingNotesConnect })).toBeNull();
  expect(api.retry).toHaveBeenCalledOnce();
});

it("names the parts without a transcript once per stretch, also with finished notes", async () => {
  const gap = { startMs: 300_000, endMs: 600_000 };
  open({ phase: "complete", missing: [{ ...gap, channel: "mic" }, { ...gap, channel: "system" }],
    notes: { title: "Review", tldr: "Done.", topics: [], decisions: [], promises: [] } });
  expect(await screen.findByText(en.meetingMissingPart.replace("{times}", `5:00${en.rangeSeparator}10:00`))).toBeTruthy();
});

it.each([undefined, "claude-opus-5-5", "claude-sonnet-5-6", "gpt-6-luna"])(
  "shows a byline for a substitute notes writer %s", async (writerModel) => {
    open({ phase: "complete", notes: {
      title: "Review", tldr: "Synthetic summary.", topics: [], decisions: [], promises: [], writerModel,
    } });
    await screen.findByText("Synthetic summary.");
    if (writerModel === "claude-sonnet-5-6") {
      expect(screen.getByText("Written by Sonnet 5.6")).toBeTruthy();
    } else if (writerModel === "gpt-6-luna") {
      expect(screen.getByText(/Written by GPT-6 Luna/)).toBeTruthy();
      await userEvent.click(screen.getByRole("button", { name: en.meetingNotesConnectClaude }));
      expect(takeSettingsSection()).toBe("providers");
    } else {
      expect(screen.queryByText(/Written by/)).toBeNull();
    }
  },
);

it("says when a recording holds no speech", async () => {
  open({ phase: "failed", segments: [], error: "no speech recognized" });
  expect(await screen.findByText(en.meetingNoSpeech)).toBeTruthy();
});

it("saves the transcription language and goes back to Automatic", async () => {
  const setLanguage = vi.fn(async (choice: string | null) => choice);
  const api = { list: vi.fn(), detail: vi.fn(), import: vi.fn(), retry: vi.fn(), automatic: async () => true, setAutomatic: vi.fn(),
    language: async () => ({ choice: null, languages: ["ko", "en", "ja"] }), setLanguage } satisfies LocalMeetings;
  render(<LanguageProvider><MeetingPreferences api={api} /></LanguageProvider>);
  const shown = () => selectValue(selectTrigger(en.meetingLanguage));
  await waitFor(() => expect(selectTrigger(en.meetingLanguage).textContent).toContain(en.meetingLanguageAuto));
  const names = openSelect(en.meetingLanguage).getAllByRole("option").map(option => option.textContent);
  expect(names).toEqual([en.meetingLanguageAuto, "Korean", "English", "Japanese"]);
  pickOption(en.meetingLanguage, "Korean");
  await waitFor(() => expect(shown()).toBe("ko"));
  pickOption(en.meetingLanguage, en.meetingLanguageAuto);
  await waitFor(() => expect(shown()).toBe(""));
  expect(setLanguage.mock.calls).toEqual([["ko"], [null]]);
  setLanguage.mockRejectedValueOnce(new Error("offline"));
  pickOption(en.meetingLanguage, "Japanese");
  expect(await screen.findByText(en.meetingLanguageSaveFailed)).toBeTruthy();
  expect(shown()).toBe("");
});
