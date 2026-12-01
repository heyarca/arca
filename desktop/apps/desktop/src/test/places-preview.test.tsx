import { readFileSync } from "node:fs";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MemoryWiki } from "../screens/MemoryWiki";
import { Insights } from "../screens/Insights";
import { Connect } from "../screens/Connect";
import { World } from "../screens/World";
import { progress, xpForLevel } from "../data/progress";
import { useChat } from "../data/useChat";
import type { ChatThread, DesktopData } from "../data/contract";
import type { HarnessData, RunSummary } from "../data/harness";
import type { MemoryIndex, MemoryPage } from "../data/memory";
import { catalogs } from "../strings/catalog";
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

  it("Insights samples each empty panel and replaces a panel with its real rows", async () => {
    const data = fixtureData({ brainPeople: async () => [], promiseCounts: async () => ({ open: 0, done: 0, broken: 0, snoozed: 0 }) });
    function Empty() { return <Insights data={data} chat={useChat(data)} />; }
    const view = render(<Empty />);
    for (const name of [labels.insightsWhoMet, labels.insightsWhereWorked, labels.insightsProgress, labels.insightsConnections]) {
      expectHonest(await screen.findByRole("region", { name: `${name} · ${labels.sampleTag}` }));
    }
    expect(screen.queryByRole("region", { name: labels.insightsWhoMet })).toBeNull();
    view.unmount();
    const filled = fixtureData({ brainPeople: async () => [{ id: "p1", name: "Yeo Joonho", openPromises: 0 }], listChatThreads: async () => [thread("t1", "Ship it")] });
    function Filled() { return <Insights data={filled} chat={useChat(filled)} />; }
    render(<Filled />);
    const who = await screen.findByRole("region", { name: labels.insightsWhoMet });
    expect(within(who).getByText("Yeo Joonho")).toBeTruthy();
    expect(screen.queryByRole("region", { name: `${labels.insightsWhoMet} · ${labels.sampleTag}` })).toBeNull();
    expect(screen.queryByText("Hana Kim")).toBeNull();
    expect(await screen.findByRole("region", { name: labels.insightsWhereWorked })).toBeTruthy();
  });

  it("Connect samples empty People and Forward, keeps News a sample, and shows real people alone", async () => {
    const data = fixtureData({ brainPeople: async () => [] });
    function Empty() { return <Connect data={data} chat={useChat(data)} />; }
    const view = render(<Empty />);
    for (const name of [labels.connectPeople, labels.connectNews, labels.connectForward]) {
      expectHonest(await screen.findByRole("region", { name: `${name} · ${labels.sampleTag}` }));
    }
    expect(screen.getByText(labels.sampleArcasConnect)).toBeTruthy();
    view.unmount();
    const filled = fixtureData({ brainPeople: async () => [{ id: "p1", name: "Real Friend", openPromises: 1 }], listChatThreads: async () => [thread("t1", "Real chat")] });
    function Filled() { return <Connect data={filled} chat={useChat(filled)} />; }
    render(<Filled />);
    expect(await screen.findByText("Real Friend")).toBeTruthy();
    expect(await screen.findByRole("button", { name: `${labels.connectForwardAction}: Real chat` })).toBeTruthy();
    expect(samplesIn().map((s) => s.getAttribute("aria-label"))).toEqual([`${labels.connectNews} · ${labels.sampleTag}`]);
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

  it("shows level, XP rows and repairs from this Mac, and Explore only as a tagged sample", async () => {
    const states: RunSummary["state"][] = ["succeeded", "succeeded", "failed"];
    const harness = { listRuns: async () => states.map((state) => ({ run: { state } })) } as unknown as HarnessData;
    const data = fixtureData({ listChatThreads: async () => [thread("a", "A"), thread("b", "B")],
      promiseCounts: async () => ({ open: 2, done: 3, broken: 1, snoozed: 0 }) });
    function View() { return <World data={data} chat={useChat(data)} harness={harness} onTry={() => {}} />; }
    await act(async () => { render(<View />); });
    // 2 chats (20) + 1 active day (15) + 2 finished runs (50) + 3 kept promises (60) = 145 XP → level 2.
    const earned = await screen.findByRole("region", { name: labels.worldEarned });
    expect([...earned.querySelectorAll(".world-earned-name")].map((n) => n.textContent)).toEqual(
      [labels.worldSourceChats, labels.worldSourceDays, labels.worldSourceRuns, labels.worldSourcePromises]);
    expect(screen.getByLabelText(labels.worldLevel.replace("{level}", "2"))).toBeTruthy();
    const meter = screen.getByRole("progressbar", { name: labels.worldXpToNext.replace("{xp}", "155").replace("{level}", "3") });
    expect([meter.getAttribute("aria-valuenow"), meter.getAttribute("aria-valuemax")]).toEqual(["45", "200"]);
    const repairs = screen.getByRole("region", { name: labels.worldRepairs });
    expect(within(repairs).getAllByText(labels.worldRepairDone)).toHaveLength(2);
    expect(screen.getByRole("img", { name: labels.worldSceneLabel.replace("{level}", "2") })).toBeTruthy();
    // No recordings source on this host: no Recordings row, never a zero or a dash.
    expect(within(earned).queryByText(labels.worldSourceRecordings)).toBeNull();
    const explore = screen.getByRole("region", { name: `${labels.worldExplore} · ${labels.sampleTag}` });
    expectHonest(explore);
    expect(within(explore).getByText(labels.sampleArcasConnect)).toBeTruthy();
  });

  it("starts a new Arca at level 1 with nothing earned and every repair but the shelter locked", async () => {
    const data = fixtureData();
    function View() { return <World data={data} chat={useChat(data)} onTry={() => {}} />; }
    await act(async () => { render(<View />); });
    expect(await screen.findByLabelText(labels.worldLevel.replace("{level}", "1"))).toBeTruthy();
    const earned = screen.getByRole("region", { name: labels.worldEarned });
    expect(within(earned).getByText(labels.worldSourceChats).nextElementSibling?.textContent).toBe("0");
    const repairs = screen.getByRole("region", { name: labels.worldRepairs });
    expect(within(repairs).getAllByText(labels.worldRepairDone)).toHaveLength(1);
  });
});

describe("Insights readability", () => {
  const css = readFileSync("src/styles/insights.css", "utf8");
  it("never cuts a name with an ellipsis or sets text under 13px", () => {
    expect(css).not.toMatch(/text-overflow:\s*ellipsis/);
    expect([...css.matchAll(/font:\s*\d+\s+(\d+)px/g)].filter(([, size]) => Number(size) < 13)).toEqual([]);
  });
  it("reads Korean in Pretendard first", () => {
    expect(css).toMatch(/\.insights:lang\(ko\)\s*\{[^}]*--font:\s*"Pretendard"/);
  });
});
