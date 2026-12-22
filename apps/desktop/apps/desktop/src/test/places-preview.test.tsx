import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MemoryWiki } from "../screens/MemoryWiki";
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
function memoryData(index: MemoryIndex, extra: Partial<DesktopData> = {}) {
  return fixtureData({
    memoryIndex: async () => index, memorySearch: async () => ({ claims: [] }),
    memoryEntity: async (id: string): Promise<MemoryPage> => ({ entity: { id, kind: "person", name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
    memoryWritings: async () => ({ writings: [] }), memoryDays: async () => ({ days: [] }), localMeetings: noMeetings, ...extra,
  });
}
const samplesIn = (root: HTMLElement = document.body) => [...root.querySelectorAll<HTMLElement>("[data-sample]")];
/** Every sample shows its tag and nothing in it can be pressed. */
function expectHonest(sample: HTMLElement) {
  expect(within(sample).getByText(labels.sampleTag)).toBeTruthy();
  expect(sample.querySelector(".sample-body")!.hasAttribute("inert")).toBe(true);
  expect(sample.querySelectorAll("button, a[href], input")).toHaveLength(0);
}

describe("place previews: sample when empty, real when there is data", () => {
  it("Memory shows tagged samples for empty recordings, People, Projects, Writings and Biography", async () => {
    await act(async () => { render(<MemoryWiki data={memoryData(emptyIndex)} />); });
    const recent = await screen.findByRole("region", { name: `${labels.memoryRecentRecordings} · ${labels.sampleTag}` });
    expectHonest(recent);
    expect(within(recent).getByText(labels.memoryNoRecordings)).toBeTruthy();
    const people = await screen.findByRole("region", { name: `${labels.memoryPeople} · ${labels.sampleTag}` });
    expectHonest(people);
    expect(within(people).getByText(labels.memoryEmptyPeople)).toBeTruthy();
    for (const [tab, hint] of [[labels.memoryProjects, labels.memoryEmptyProjects], [labels.memoryWritings, labels.memoryEmptyWritings],
      [labels.memoryBiography, labels.memoryEmptyBiography]] as const) {
      await act(async () => { fireEvent.click(screen.getByRole("tab", { name: tab })); });
      const sample = await screen.findByRole("region", { name: `${tab} · ${labels.sampleTag}` });
      expectHonest(sample);
      expect(within(sample).getByText(hint)).toBeTruthy();
    }
  });

  it("Memory drops the sample entirely once one real person exists", async () => {
    const real: MemoryIndex = { ...emptyIndex, entries: [{ id: "p1", kind: "person", name: "Real Person", lastAt: Date.now(), role: null, org: null }] };
    const meetings = { ...noMeetings, recent: async () => [{ id: "m1", createdAt: Date.now(), phase: "complete" as const, title: "Real meeting", tldr: null, provider: null, model: null }] };
    await act(async () => { render(<MemoryWiki data={memoryData(real, { localMeetings: meetings })} />); });
    expect(await screen.findByText("Real Person")).toBeTruthy();
    expect(await screen.findByText("Real meeting")).toBeTruthy();
    expect(samplesIn()).toHaveLength(0);
    expect(screen.queryByText("Hana Kim")).toBeNull();
  });

});
