import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { MemoryWiki } from "../screens/MemoryWiki";
import { prepareNoteMarkdown } from "../data/notes";
import type { NoteRow, NotesData, NotesSnapshot } from "../data/notes";
import type { DesktopData } from "../data/contract";
import type { MemoryIndex, MemoryPage } from "../data/memory";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const emptyIndex: MemoryIndex = { ownerId: "me", entries: [], promises: [], decisions: [] };
const noMeetings = {
  list: async () => ({ meetings: [], promises: [] }), recent: async () => [], detail: async () => { throw new Error("unused"); },
  import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async (v: boolean) => v,
};
const row = (id: string, section: NoteRow["section"], title: string, extra: Partial<NoteRow> = {}): NoteRow =>
  ({ id, source: "obsidian", section, title, detail: null, date: null, mtimeMs: 1_700_000_000_000, ...extra });
const vault = { id: "v1", name: "Synthetic Vault", open: true };

// Synthetic notes only: invented names, never anything from a real vault.
const NOTES: NoteRow[] = [
  row("People/Ada Example.md", "people", "Ada Example", { detail: "Designer · Lumen" }),
  row("Projects/Pilot Plan.md", "projects", "Pilot Plan", { detail: "active" }),
  row("Daily/2026-11-24.md", "biography", "2026-11-24", { date: "2026-11-24" }),
  row("Ideas/One screen.md", "writings", "One screen only"),
];

function notesApi(snap: NotesSnapshot): NotesData & { connect: ReturnType<typeof vi.fn> } {
  let current = snap;
  return {
    snapshot: async () => current,
    connect: vi.fn(async () => { current = { ...snap, vault, notes: NOTES }; return current; }),
    disconnect: async () => { current = { ...snap, vault: null, notes: [] }; return current; },
    search: async (q) => NOTES.filter((n) => n.title.toLowerCase().includes(q.toLowerCase())),
    read: async (id) => ({ path: id, markdown: `---\ntype: person\n---\n# ${id}\n\nSee [[Pilot Plan]].`, mtimeMs: 1 }),
  };
}

function data(api: NotesData | undefined, index: MemoryIndex = emptyIndex): DesktopData {
  return fixtureData({
    ...(api ? { notes: api } : {}),
    memoryIndex: async () => index, memorySearch: async () => ({ claims: [] }),
    memoryEntity: async (id: string): Promise<MemoryPage> => ({ entity: { id, kind: "person", name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
    memoryWritings: async () => ({ writings: [] }), memoryDays: async () => ({ days: [] }), localMeetings: noMeetings,
  });
}

const detectedOnly: NotesSnapshot = { vault: null, detected: [vault], notes: [], truncated: false };
const connected: NotesSnapshot = { vault, detected: [vault], notes: NOTES, truncated: false };

describe("Memory with an Obsidian vault", () => {
  it("offers the detected vault by name and fills the empty wiki with its notes on one click", async () => {
    const api = notesApi(detectedOnly);
    await act(async () => { render(<MemoryWiki data={data(api)} />); });
    expect(await screen.findByRole("region", { name: labels.memoryObsidianTitle })).toBeTruthy();
    expect(screen.getByText(labels.memoryEmptyPeople)).toBeTruthy();
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.memoryObsidianConnect.replace("{name}", "Synthetic Vault") })); });
    expect(api.connect).toHaveBeenCalledWith("v1");
    const people = await screen.findByRole("navigation", { name: labels.memoryPeople });
    expect(within(people).getByText("Ada Example")).toBeTruthy();
    expect(within(people).getByText("Designer · Lumen")).toBeTruthy();
    expect(screen.queryByText(labels.memoryEmptyPeople)).toBeNull();
    expect(screen.queryByRole("region", { name: labels.memoryObsidianTitle })).toBeNull();
    for (const [tab, title] of [[labels.memoryProjects, "Pilot Plan"], [labels.memoryWritings, "One screen only"]] as const) {
      await act(async () => { fireEvent.click(screen.getByRole("tab", { name: tab })); });
      expect(await screen.findByText(title)).toBeTruthy();
    }
  });

  it("lists daily notes in Biography, also on days Arca knows nothing about, and opens them", async () => {
    await act(async () => { render(<MemoryWiki data={data(notesApi(connected))} />); });
    await act(async () => { fireEvent.click(screen.getByRole("tab", { name: labels.memoryBiography })); });
    fireEvent.click(await screen.findByRole("button", { name: /November 24, 2026/ }));
    expect(await screen.findByRole("heading", { name: /November 24, 2026/ })).toBeTruthy();
    await act(async () => { fireEvent.click(within(screen.getByRole("article")).getByRole("button", { name: new RegExp(labels.memoryDailyNote) })); });
    expect(await screen.findByRole("heading", { name: "Daily/2026-11-24.md" })).toBeTruthy();
  });

  it("opens a note in the Markdown viewer, rendered by default with a raw toggle", async () => {
    await act(async () => { render(<MemoryWiki data={data(notesApi(connected))} />); });
    await act(async () => { fireEvent.click(await screen.findByText("Ada Example")); });
    const panel = await screen.findByRole("complementary", { name: /Ada Example/ });
    expect(await within(panel).findByRole("heading", { name: "People/Ada Example.md" })).toBeTruthy();
    expect(within(panel).queryByText(/type: person/)).toBeNull();
    await act(async () => { fireEvent.click(within(panel).getByRole("radio", { name: labels.mdSource })); });
    expect(within(panel).getByText(/type: person/)).toBeTruthy();
  });

  it("searches the notes alongside the brain", async () => {
    await act(async () => { render(<MemoryWiki data={data(notesApi(connected))} />); });
    await screen.findByText("Ada Example");
    await act(async () => { fireEvent.change(screen.getByRole("searchbox"), { target: { value: "pilot" } }); await new Promise((r) => setTimeout(r, 250)); });
    const list = screen.getByRole("navigation", { name: labels.memorySearch });
    expect(await within(list).findByText("Pilot Plan")).toBeTruthy();
    expect(within(list).getByRole("heading", { name: labels.memoryNotes })).toBeTruthy();
  });

  it("makes no connect offer when there is no vault and the wiki already has data", async () => {
    const real: MemoryIndex = { ...emptyIndex, entries: [{ id: "p1", kind: "person", name: "Real Person", lastAt: Date.now(), role: null, org: null }] };
    await act(async () => { render(<MemoryWiki data={data(notesApi({ vault: null, detected: [], notes: [], truncated: false }), real)} />); });
    expect(await screen.findByText("Real Person")).toBeTruthy();
    expect(screen.queryByRole("region", { name: labels.memoryObsidianTitle })).toBeNull();
  });

  it("makes no connect offer in a build without local notes", async () => {
    await act(async () => { render(<MemoryWiki data={data(undefined)} />); });
    expect(await screen.findByText(labels.memoryEmptyPeople)).toBeTruthy();
    expect(screen.queryByRole("region", { name: labels.memoryObsidianTitle })).toBeNull();
  });
});

describe("note text for the viewer", () => {
  it("drops front matter and shows [[wikilinks]] as their label", () => {
    expect(prepareNoteMarkdown("---\ntype: person\n---\n# Ada\n\nMet [[Bo Example|Bo]] about [[Pilot Plan#Goals]]. ![[scan.png]]"))
      .toBe("# Ada\n\nMet Bo about Pilot Plan. ");
  });
  it("leaves a note without front matter unchanged", () => {
    expect(prepareNoteMarkdown("# Plain\n\nText")).toBe("# Plain\n\nText");
  });
});
