import { readFileSync } from "node:fs";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MemoryWiki } from "../screens/MemoryWiki";
import { ActionsPlace } from "../screens/ActionsPlace";
import { Connect } from "../screens/Connect";
import { progress, xpForLevel } from "../data/progress";
import { useChat } from "../data/useChat";
import type { ChatThread, DesktopData } from "../data/contract";
import type { MemoryIndex, MemoryPage } from "../data/memory";
import { catalogs } from "../strings/catalog";
import { connectCopy } from "../strings/connectCopy";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const now = () => new Date().toISOString();
const thread = (id: string, title: string): ChatThread => ({ id, title, createdAt: now(), updatedAt: now(),
  messages: [{ id: `${id}-m`, role: "user", markdown: "hi", createdAt: now() }] });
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

  it("Actions samples the empty ledger and focus panels and replaces them with real rows", async () => {
    const recaps = { docs: [], unseen: [], seen: new Set<string>(), markSeen: () => {}, fresh: null, dismissFresh: () => {}, enabled: false };
    const props = { recaps, onOpenPromise: () => {}, onOpenChat: () => {}, onOpenRuns: () => {} };
    const data = fixtureData({ memoryIndex: async () => emptyIndex, listChatThreads: async () => [] });
    function Empty() { return <ActionsPlace data={data} chat={useChat(data)} {...props} />; }
    const view = render(<Empty />);
    for (const name of [labels.ledgerTitle, labels.focusTitle]) {
      expectHonest(await screen.findByRole("region", { name: `${name} · ${labels.sampleTag}` }));
    }
    expect(screen.queryByRole("region", { name: labels.ledgerTitle })).toBeNull();
    view.unmount();
    const owed: MemoryIndex = { ...emptyIndex, entries: [{ id: "p1", kind: "person", name: "Yeo Joonho", lastAt: Date.now(), role: null, org: null }],
      promises: [{ id: "x", promisorId: "me", beneficiaryId: "p1", projectIds: [], action: "Send the deck", status: "open", dueAt: null, dueLocalDate: null, dueTimezone: null, source: null }] };
    const filled = fixtureData({ memoryIndex: async () => owed, listChatThreads: async () => [thread("t1", "Ship it")] });
    function Filled() { return <ActionsPlace data={filled} chat={useChat(filled)} {...props} />; }
    render(<Filled />);
    const ledgerPanel = await screen.findByRole("region", { name: labels.ledgerTitle });
    expect(within(ledgerPanel).getByText("Yeo Joonho")).toBeTruthy();
    expect(screen.queryByRole("region", { name: `${labels.ledgerTitle} · ${labels.sampleTag}` })).toBeNull();
    expect(screen.queryByText("Taemin Kang")).toBeNull();
  });

  it("Connect shows bundled sample chats under one Sample tag, and real people alone below it", async () => {
    const data = fixtureData({ brainPeople: async () => [] });
    function Empty() { return <Connect data={data} chat={useChat(data)} />; }
    const view = render(<Empty />);
    const sample = await screen.findByRole("region", { name: `${connectCopy.en.messages} · ${labels.sampleTag}` });
    expect(within(sample).getByText(labels.sampleTag)).toBeTruthy();
    expect(within(sample).getByText(connectCopy.en.sampleHint)).toBeTruthy();
    expect(samplesIn()).toHaveLength(1);
    view.unmount();
    const filled = fixtureData({ brainPeople: async () => [{ id: "p1", name: "Real Friend", openPromises: 1 }], listChatThreads: async () => [thread("t1", "Real chat")] });
    function Filled() { return <Connect data={filled} chat={useChat(filled)} />; }
    render(<Filled />);
    const people = within(await screen.findByRole("region", { name: labels.connectPeople }));
    expect(await people.findByText("Real Friend")).toBeTruthy();
    // The real person is outside the sample, and the sample holds none of the real names.
    expect(samplesIn()[0]!.textContent).not.toContain("Real Friend");
    expect(samplesIn().map((s) => s.getAttribute("aria-label"))).toEqual([`${connectCopy.en.messages} · ${labels.sampleTag}`]);
  });
});

describe("World XP from real counts", () => {
  it("adds XP per counted item, skips missing sources, and levels at 100, 300, 600", () => {
    expect([1, 2, 3, 4].map(xpForLevel)).toEqual([0, 100, 300, 600]);
    expect(progress({})).toMatchObject({ xp: 0, level: 1, rows: [], toNext: 100 });
    const grown = progress({ chats: 4, days: 2, recordings: 3, runs: null, promises: 1 });
    expect(grown.rows.map((r) => r.source)).toEqual(["chats", "days", "recordings", "promises"]);
    expect(grown.xp).toBe(4 * 10 + 2 * 15 + 3 * 30 + 20);
    expect(grown).toMatchObject({ level: 2, intoLevel: 80, levelSpan: 200, toNext: 120 });
    expect(progress({ chats: 30 })).toMatchObject({ xp: 300, level: 3, intoLevel: 0 });
  });
});

describe("Actions readability", () => {
  const css = readFileSync("src/styles/actions-place.css", "utf8");
  it("never cuts a name with an ellipsis or sets text under 13px", () => {
    expect(css).not.toMatch(/text-overflow:\s*ellipsis/);
    expect([...css.matchAll(/font:\s*\d+\s+(\d+)px/g)].filter(([, size]) => Number(size) < 13)).toEqual([]);
  });
  it("keeps Korean words whole", () => {
    expect(css).toMatch(/\.actions-half:lang\(ko\)\s*\{[^}]*word-break:\s*keep-all/);
  });
});
