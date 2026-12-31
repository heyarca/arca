import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { GeneralSettings } from "../components/settings/GeneralSettings";
import type { LocalMeetings, NoteLength } from "../data/localMeetings";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const en = catalogs.en;

function show(over: Partial<LocalMeetings> = {}) {
  const meetings = {
    noteStyle: vi.fn(async () => ({ length: "standard" as NoteLength, style: "Short lines." })),
    setNoteLength: vi.fn(async (length: NoteLength) => length),
    setNoteStyle: vi.fn(async (text: string) => text.trim()),
    ...over,
  } as unknown as LocalMeetings;
  render(<LanguageProvider><GeneralSettings data={fixtureData({ localMeetings: meetings })} /></LanguageProvider>);
  return meetings;
}

describe("Settings → General → Meeting notes", () => {
  it("shows the saved length and wish, and says when they apply", async () => {
    show();
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: en.saNoteStyle });
    await waitFor(() => expect(box.value).toBe("Short lines."));
    expect(box.maxLength).toBe(500);
    expect(box.placeholder).toBe(en.saNoteStyleHint);
    expect(screen.getByRole("button", { name: en.saNoteStandard }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText(en.saNoteStyleNote)).toBeTruthy();
  });

  it("saves the length and the wish, and clears the wish when it is emptied", async () => {
    const meetings = show();
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: en.saNoteStyle });
    await waitFor(() => expect(box.value).toBe("Short lines."));
    fireEvent.click(screen.getByRole("button", { name: en.saNoteDetailed }));
    await waitFor(() => expect(meetings.setNoteLength).toHaveBeenCalledWith("detailed"));
    await waitFor(() => expect(screen.getByRole("button", { name: en.saNoteDetailed }).getAttribute("aria-pressed")).toBe("true"));
    const save = screen.getByRole<HTMLButtonElement>("button", { name: en.saSave });
    expect(save.disabled).toBe(true);
    fireEvent.change(box, { target: { value: "  Decisions in one line.  " } });
    fireEvent.click(save);
    await waitFor(() => expect(meetings.setNoteStyle).toHaveBeenCalledWith("  Decisions in one line.  "));
    await waitFor(() => expect(box.value).toBe("Decisions in one line."));
    fireEvent.change(box, { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: en.saSave }));
    await waitFor(() => expect(meetings.setNoteStyle).toHaveBeenLastCalledWith(""));
    await waitFor(() => expect(box.value).toBe(""));
  });

  it("shows an error when saving fails, with the saved length and the text as typed", async () => {
    const meetings = show({ setNoteStyle: vi.fn(async () => { throw new Error("down"); }), setNoteLength: vi.fn(async () => { throw new Error("down"); }) });
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: en.saNoteStyle });
    await waitFor(() => expect(box.value).toBe("Short lines."));
    fireEvent.change(box, { target: { value: "Something else" } });
    fireEvent.click(screen.getByRole("button", { name: en.saNoteBrief }));
    expect((await screen.findByRole("alert")).textContent).toBe(en.saSaveFailed);
    expect(screen.getByRole("button", { name: en.saNoteStandard }).getAttribute("aria-pressed")).toBe("true");
    expect(box.value).toBe("Something else");
    fireEvent.click(screen.getByRole("button", { name: en.saSave }));
    await waitFor(() => expect(meetings.setNoteStyle).toHaveBeenCalled());
    await waitFor(() => expect(box.disabled).toBe(false));
    expect(box.value).toBe("Something else");
    expect((await screen.findByRole("alert")).textContent).toBe(en.saSaveFailed);
  });

  it("is absent when the host has no note settings", async () => {
    render(<LanguageProvider><GeneralSettings data={fixtureData({ localMeetings: undefined })} /></LanguageProvider>);
    await waitFor(() => expect(screen.queryByRole("textbox", { name: en.saNoteStyle })).toBeNull());
  });
});
