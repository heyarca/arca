import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import type { DesktopData } from "../data/contract";
import type { MemoryIndex, MemoryPage } from "../data/memory";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const emptyIndex: MemoryIndex = { ownerId: "me", entries: [], promises: [], decisions: [] };
const noMeetings = {
  list: async () => ({ meetings: [], promises: [] }), recent: async () => [], library: async () => [], detail: async () => { throw new Error("unused"); },
  import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async (v: boolean) => v,
};
/** A Mac Arca was just installed on: nothing recorded, no chats, nothing in the wiki. */
const newMac = (extra: Partial<DesktopData> = {}) => fixtureData({
  memoryIndex: async () => emptyIndex, memorySearch: async () => ({ claims: [] }),
  memoryEntity: async (id: string): Promise<MemoryPage> => ({ entity: { id, kind: "person", name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
  memoryWritings: async () => ({ writings: [] }), memoryDays: async () => ({ days: [] }), localMeetings: noMeetings, ...extra,
});

describe.each(["en", "ko"] as const)("a new Mac in %s", (lang) => {
  const labels = catalogs[lang];

  it("opens on Recordings and says how the first one gets there", async () => {
    localStorage.setItem("appLanguage", lang);
    render(<App data={newMac()} />);
    expect(await screen.findByText(labels.meetingNoRecordings)).toBeTruthy();
  });

  it("says what will fill each part of the Wiki, with nothing made up in it", async () => {
    localStorage.setItem("appLanguage", lang);
    render(<App data={newMac()} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.libraryUiWiki }));
    const recent = within(await screen.findByRole("region", { name: labels.memoryRecentRecordings }));
    expect(await recent.findByText(labels.memoryNoRecordings)).toBeTruthy();
    expect(recent.queryByRole("button")).toBeNull();
    for (const [tab, text] of [[labels.memoryPeople, labels.memoryEmptyPeople], [labels.memoryProjects, labels.memoryEmptyProjects],
      [labels.memoryWritings, labels.memoryEmptyWritings], [labels.memoryBiography, labels.memoryEmptyBiography]] as const) {
      fireEvent.click(screen.getByRole("tab", { name: tab }));
      const list = await screen.findByRole("navigation", { name: tab });
      await waitFor(() => expect(list.textContent).toBe(text));
    }
  });
});

it("shows the first real recording and person instead of the empty lines", async () => {
  const labels = catalogs.en;
  const row = { id: "m1", createdAt: Date.parse("2026-12-04T09:00:00Z"), phase: "complete" as const, title: "Design sync", tldr: null, provider: null, model: null };
  render(<App data={newMac({
    memoryIndex: async () => ({ ...emptyIndex, entries: [{ id: "p1", kind: "person", name: "Riley Example", lastAt: row.createdAt, role: null, org: null }] }),
    localMeetings: { ...noMeetings, recent: async () => [row], library: async () => [row] },
  })} />);
  expect(await screen.findByRole("button", { name: /Design sync/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.libraryUiWiki }));
  expect(await screen.findByRole("button", { name: "Riley Example" })).toBeTruthy();
  expect(screen.queryByText(labels.memoryEmptyPeople)).toBeNull();
  const recent = within(screen.getByRole("region", { name: labels.memoryRecentRecordings }));
  expect(await recent.findByRole("button", { name: /Design sync/ })).toBeTruthy();
  expect(recent.queryByText(labels.memoryNoRecordings)).toBeNull();
});
