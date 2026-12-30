import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { buildSection, promiseGroups, searchIndex, sortedDecisions } from "../data/memory";
import type { MemoryClaim, MemoryDay, MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise } from "../data/memory";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const NOW = new Date("2026-12-01T09:00:00Z");
const DAY = 86_400_000;
const at = (days: number) => NOW.getTime() + days * DAY;

const source = { eventId: "e1", channel: "t3" as const, occurredAt: at(-1), threadId: "thread-1", title: "Pilot planning", quote: "I'll send Hana the estimate", before: "Sure. ", after: " by Friday." };
const promise = (id: string, promisorId: string, beneficiaryId: string, dueAt: number | null, projectIds: string[] = []): MemoryPromise =>
  ({ id, promisorId, beneficiaryId, projectIds, action: `Action ${id}`, status: "open", dueAt, dueLocalDate: null, dueTimezone: null, source });
const decision = (id: string, value: string, validFrom: number, extra: Partial<MemoryDecision> = {}): MemoryDecision => ({
  id, subjectId: "proj", slotKey: "proj\u001fdecision\u001flaunch", predicate: "decision", value, objectEntityId: null, validFrom, validTo: null,
  provenance: "ai", superseded: false, why: null, decidedBy: "me", evidence: [source], replacedBy: null, ...extra,
});

function index(): MemoryIndex {
  return {
    ownerId: "me",
    entries: [
      { id: "recent", kind: "person", name: "Recent Ra", lastAt: at(-1), role: null, org: null },
      { id: "older", kind: "person", name: "Older Oh", lastAt: at(-5), role: null, org: null },
      { id: "soon", kind: "person", name: "Soon Seo", lastAt: at(-9), role: null, org: null },
      { id: "late", kind: "person", name: "Late Lee", lastAt: at(-20), role: "Designer", org: { id: "acme", name: "Acme" } },
      { id: "acme", kind: "org", name: "Acme", lastAt: at(-20), role: null, org: null },
      { id: "proj", kind: "project", name: "Pilot", lastAt: at(-1), role: null, org: null },
      { id: "quiet", kind: "project", name: "Quiet", lastAt: at(-2), role: null, org: null },
      { id: "topic", kind: "topic", name: "Billing", lastAt: null, role: null, org: null },
    ],
    promises: [
      promise("p-soon", "me", "soon", at(2), ["proj"]),
      promise("p-late", "late", "me", at(-1)),
      promise("p-later", "me", "late", at(9)),
    ],
    decisions: [
      decision("d-old", "We decided to launch on Monday.", at(-6), { validTo: at(-2), replacedBy: "d-new" }),
      decision("d-new", "We decided to launch on Friday.", at(-2), { why: "QA needs two more days" }),
    ],
  };
}

describe("Memory data mapping", () => {
  it("pins people with open promises in Needs you, overdue first, then the nearest due date", () => {
    const { needsYou, rest } = buildSection(index(), "person", null, NOW);
    expect(needsYou.map((r) => r.id)).toEqual(["late", "soon"]);
    expect(needsYou[0]).toMatchObject({ promiseCount: 2, overdue: true });
    expect(needsYou[1]).toMatchObject({ promiseCount: 1, overdue: false });
    expect(rest.map((r) => r.id)).toEqual(["recent", "older"]);
  });

  it("counts what the person using Arca promised under their own name or \"Me\", and lists neither", () => {
    const state = index();
    const named = (id: string, name: string, kind: "person" | "project" = "person") => ({ id, kind, name, lastAt: at(0), role: null, org: null });
    state.entries.push(named("said-me", "Me"), named("dana", "Dana Lee"), named("dana-site", "Dana Lee", "project"));
    state.promises = [promise("p1", "said-me", "older", at(2), ["quiet"]), promise("p2", "recent", "dana", at(3)), promise("p3", "soon", "late", at(1))];
    const people = buildSection(state, "person", "Dana Lee", NOW);
    expect(people.needsYou.map((r) => [r.id, r.promiseCount])).toEqual([["older", 1], ["recent", 1]]);
    expect(people.rest.map((r) => r.id)).toEqual(["soon", "late"]);
    // A project can have their name and is still one.
    expect(buildSection(state, "project", "Dana Lee", NOW)).toMatchObject({ needsYou: [{ id: "quiet" }], rest: [{ id: "dana-site" }, { id: "proj" }] });
    // Without a name only "Me" is known to be them.
    expect(buildSection(state, "person", null, NOW).needsYou.map((r) => r.id)).toEqual(["older"]);
    expect(buildSection(state, "person", null, NOW).rest.map((r) => r.id)).toContain("dana");
  });

  it("counts a project's promises from the events they came from", () => {
    const { needsYou, rest } = buildSection(index(), "project", null, NOW);
    expect(needsYou.map((r) => r.id)).toEqual(["proj"]);
    expect(rest.map((r) => r.id)).toEqual(["quiet"]);
  });

  it("groups promises into I owe and Owed to me, overdue first then by due date", () => {
    const ledger = index();
    ledger.promises.push(promise("third-party", "late", "soon", at(3)));
    const { iOwe, owedToMe } = promiseGroups(ledger, NOW);
    expect(iOwe.map((p) => p.id)).toEqual(["p-soon", "p-later"]);
    expect(owedToMe.map((p) => p.id)).toEqual(["p-late"]);
  });

  it("orders decisions newest first and keeps the replaced one", () => {
    expect(sortedDecisions(index()).map((d) => d.id)).toEqual(["d-new", "d-old"]);
  });

  it("searches across sections, including orgs and topics the nav never lists", () => {
    const groups = searchIndex(index(), "acme", null);
    expect(groups.people.map((e) => e.id)).toEqual(["late"]);
    expect(groups.others.map((e) => e.id)).toEqual(["acme"]);
    expect(searchIndex(index(), "friday", null).decisions.map((d) => d.id)).toEqual(["d-new"]);
    expect(searchIndex(index(), "Billing", null).others.map((e) => e.id)).toEqual(["topic"]);
  });
});

function memoryData(state: { index: MemoryIndex }) {
  return fixtureData({
    memoryIndex: async () => state.index,
    memoryEntity: async (id: string): Promise<MemoryPage> => {
      const entry = state.index.entries.find((e) => e.id === id)!;
      return { entity: { id, kind: entry.kind, name: entry.name }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] };
    },
    memorySearch: async () => ({ claims: [] }),
  });
}

// The app opens on the Notetaker; the Wiki is its other side.
const openWiki = async () => fireEvent.click(await screen.findByRole("button", { name: labels.libraryUiWiki }));

// Dates leave out the current year, so these stand still in one.
const inDecember = () => { vi.useFakeTimers({ toFake: ["Date"] }); vi.setSystemTime(NOW); };

describe("the Wiki side", () => {
  beforeEach(inDecember);

  it("says the memory cannot be read instead of inventing pages", async () => {
    render(<App data={fixtureData()} />);
    await openWiki();
    expect(await screen.findByText(labels.memoryUnavailable)).toBeTruthy();
  });

  it("shows the segments in order with Needs you pinned and the promise count", async () => {
    render(<App data={memoryData({ index: index() })} />);
    await openWiki();
    const tabs = await screen.findAllByRole("tab");
    expect(tabs.map((tab) => tab.textContent)).toEqual([labels.memoryPeople, labels.memoryProjects, labels.memoryWritings, labels.memoryBiography]);
    const pinned = (await screen.findByRole("heading", { name: labels.memoryNeedsYou })).closest("section")!;
    expect(within(pinned).getAllByRole("button").map((b) => b.querySelector(".memory-row-title")?.textContent)).toEqual(["Late Lee", "Soon Seo"]);
    expect(within(pinned).getByText("2 promises").getAttribute("data-overdue")).toBe("true");
    expect(screen.queryByText("Billing")).toBeNull();
  });

  it("reads decisions as declarations and strikes the replaced one through with a link forward", async () => {
    render(<App data={memoryData({ index: index() })} />);
    await openWiki();
    // Decisions live inside the project page.
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryProjects }));
    fireEvent.click(await screen.findByRole("button", { name: /^Pilot/ }));
    fireEvent.click(await within(screen.getByRole("article")).findByRole("button", { name: /launch on Monday/ }));
    const page = screen.getByRole("article");
    expect(within(page).getByRole("heading", { name: "We decided to launch on Monday." }).getAttribute("data-struck")).toBe("true");
    expect(within(page).getByRole("heading", { name: labels.memoryHistory })).toBeTruthy();
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryReplacedBy }));
    expect(await within(page).findByText("Why: QA needs two more days")).toBeTruthy();
  });

  it("swaps the list for grouped search results and restores the segment when cleared", async () => {
    render(<App data={memoryData({ index: index() })} />);
    await openWiki();
    const search = await screen.findByRole("searchbox", { name: labels.memorySearch });
    fireEvent.change(search, { target: { value: "Billing" } });
    expect(await screen.findByRole("heading", { name: labels.memoryOthers })).toBeTruthy();
    fireEvent.change(search, { target: { value: "" } });
    expect(await screen.findByRole("heading", { name: labels.memoryNeedsYou })).toBeTruthy();
  });

  it("opens a promise with its source span and a link back to the chat", async () => {
    const opened: string[] = [];
    const data = memoryData({ index: index() });
    data.readChatThread = async (id) => { opened.push(id); return { id, title: "Pilot planning", createdAt: "", updatedAt: "", messages: [] } as never; };
    render(<App data={data} />);
    await openWiki();
    // Promises surface through search and the pages; the promise page keeps its source span.
    fireEvent.change(await screen.findByRole("searchbox", { name: labels.memorySearch }), { target: { value: "p-soon" } });
    fireEvent.click(await screen.findByRole("button", { name: /Action p-soon/ }));
    const page = screen.getByRole("article");
    expect(within(page).getByText("I'll send Hana the estimate").tagName).toBe("MARK");
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryOpenSource }));
    await waitFor(() => expect(opened).toEqual(["thread-1"]));
  });

  it("shows new memory without a reload", async () => {
    const state: { index: MemoryIndex } = { index: { ...index(), entries: [], promises: [], decisions: [] } };
    render(<App data={memoryData(state)} />);
    await openWiki();
    expect(await screen.findByText(labels.memoryEmptyPeople)).toBeTruthy();
    state.index = index();
    expect(await screen.findByText("Recent Ra", {}, { timeout: 5000 })).toBeTruthy();
  });
});

describe("Memory spec 2026-12-01", () => {
  beforeEach(inDecember);

  const meetings = {
    list: async () => ({ meetings: [
      { id: "m3", createdAt: at(-1), phase: "complete" as const, title: "Pilot planning", tldr: null, durationMs: 32 * 60_000, provider: null, model: null },
      { id: "m2", createdAt: at(-2), phase: "transcribing" as const, title: null, tldr: null, provider: null, model: null },
      { id: "m1", createdAt: at(-3), phase: "complete" as const, title: "Weekly sync", tldr: null, durationMs: 60_000, provider: null, model: null },
      { id: "m0", createdAt: at(-4), phase: "complete" as const, title: "Old one", tldr: null, provider: null, model: null },
    ], promises: [] }),
    detail: async () => { throw new Error("not used"); },
    import: async () => "", retry: async () => "", automatic: async () => true, setAutomatic: async (v: boolean) => v,
  };

  it("lists recordings with their current states", async () => {
    render(<App data={{ ...memoryData({ index: index() }), localMeetings: meetings }} />);
    // A finished recording says when it was and how long; only one that is not finished says where it stands.
    expect((await screen.findByRole("button", { name: /Pilot planning/ })).textContent).toMatch(/^Pilot planning\d{1,2}:\d{2} [AP]M · 32 min$/);
    expect(screen.getByRole("button", { name: new RegExp(labels.meetingUntitled) }).textContent).toContain(labels.meetingTranscribing);
    expect(screen.getByRole("button", { name: /Old one/ })).toBeTruthy();
  });

  it("reports a failed recordings list and distinguishes failed recordings", async () => {
    const list = vi.fn(async () => { throw new Error("unavailable"); });
    const view = render(<App data={{ ...memoryData({ index: index() }), localMeetings: { ...meetings, list } }} />);
    expect((await screen.findByRole("alert")).textContent).toBe(labels.meetingLoadError);
    expect(screen.queryByText(labels.meetingNoRecordings)).toBeNull();
    view.unmount();
    const row = (await meetings.list()).meetings[0]!;
    render(<App data={{ ...memoryData({ index: index() }), localMeetings: { ...meetings, list: async () => ({ meetings: [{ ...row, phase: "failed" as const }], promises: [] }) } }} />);
    expect((await screen.findByRole("button", { name: /Pilot planning/ })).textContent).toContain(labels.meetingFailed);
  });

  it("lists only the user's own writings", async () => {
    const data = { ...memoryData({ index: index() }), memoryWritings: async () => ({ writings: [{ ...decision("w1", "My plan for the week", at(-1)), predicate: "note" as const, provenance: "user" as const }] }) };
    render(<App data={data} />);
    await openWiki();
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryWritings }));
    fireEvent.click(await screen.findByRole("button", { name: /My plan for the week/ }));
    expect((await within(screen.getByRole("article")).findByText("My plan for the week")).className).toBe("memory-writing");
  });

  it("lists Biography by day, a page at a time, and opens one day", async () => {
    const turn = (eventId: string) => ({ eventId, channel: "t3" as const, occurredAt: at(-1), threadId: "thread-1", title: "Pilot planning" });
    const day = (key: string, extra: Partial<MemoryDay> = {}): MemoryDay => ({ day: key, key, summary: null, episodes: [turn(key)], people: [], promises: [], decisions: [], ...extra });
    const pages: Record<string, MemoryDay[]> = {
      "": [day("2026-11-30", { episodes: [turn("e1"), turn("e2"), { ...turn("e3"), title: "Tax filing" }], people: [{ id: "late", name: "Late Lee" }],
        promises: [promise("p-late", "late", "me", at(-1))], decisions: [decision("d-new", "We decided to launch on Friday.", at(-2)), decision("d-gone", "We decided to wait.", at(-2))] }), day("2026-11-29", { summary: "Quiet day." })],
      "2026-11-29": [day("2026-10-02")],
    };
    render(<App data={{ ...memoryData({ index: index() }), memoryDays: async (before) => ({ days: pages[before ?? ""] ?? [] }) }} />);
    await openWiki();
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryBiography }));
    const list = within(await screen.findByRole("navigation", { name: labels.memoryBiography }));
    const rows = () => list.getAllByRole("button").map((row) => [...row.querySelectorAll(".memory-row-text > span")].map((part) => part.textContent));
    fireEvent.click(await list.findByRole("button", { name: labels.memoryEarlier }));
    // The last page is in, so nothing earlier is offered.
    await waitFor(() => expect(rows()).toEqual([
      ["Monday, November 30", "Pilot planning · Tax filing"], ["Sunday, November 29", "Quiet day."], ["Friday, October 2", "Pilot planning"],
    ]));
    fireEvent.click(list.getByRole("button", { name: /November 30/ }));
    const page = within(screen.getByRole("article"));
    expect(page.getByRole("button", { name: "We decided to launch on Friday." })).toBeTruthy();
    // Edited since this day was read: still told, but there is no page to open any more.
    expect(page.getByText("We decided to wait.")).toBeTruthy();
    expect(page.queryByRole("button", { name: "We decided to wait." })).toBeNull();
    expect(page.getByRole("button", { name: /Tax filing/ })).toBeTruthy();
    fireEvent.click(page.getByRole("button", { name: "Late Lee" }));
    expect(await page.findByRole("heading", { name: "Late Lee" })).toBeTruthy();
  });

  it("lists a person's episodes newest first and opens the meeting in Recordings", async () => {
    const data = { ...memoryData({ index: index() }), localMeetings: meetings };
    data.memoryEntity = async (id: string) => ({ entity: { id, kind: "person", name: "Late Lee" }, facts: [], history: [], owedBy: [], owedTo: [], links: [],
      events: [
        { eventId: "e2", channel: "recording", occurredAt: at(-1), threadId: null, meetingId: "m3", title: "Pilot planning", tldr: "Agreed the pilot scope." },
        { eventId: "e1", channel: "t3", occurredAt: at(-5), threadId: "thread-1", title: "Estimate follow-up" },
      ] });
    render(<App data={data} />);
    await openWiki();
    fireEvent.click(await screen.findByRole("button", { name: /^Late Lee/ }));
    const page = screen.getByRole("article");
    expect(await within(page).findByRole("heading", { name: labels.memoryHappened })).toBeTruthy();
    const episodes = within(page).getAllByRole("button", { name: /Pilot planning|Estimate follow-up/ });
    expect(episodes[0]!.textContent).toContain("Pilot planning");
    fireEvent.click(episodes[0]!);
    expect(await screen.findByText(labels.meetingImport)).toBeTruthy();
  });
});

describe("a page in the Wiki", () => {
  beforeEach(inDecember);
  const recording = { ...source, eventId: "e2", channel: "recording" as const, threadId: null, meetingId: "m3", title: "Pilot planning", quote: "", before: "", after: "" };
  const role = (id: string, value: string, extra: Partial<MemoryClaim> = {}): MemoryClaim =>
    ({ ...decision(id, value, at(-20)), subjectId: "late", slotKey: "late\u001frole", predicate: "role", ...extra });
  const late: MemoryPage = {
    entity: { id: "late", kind: "person", name: "Late Lee" },
    facts: [role("r3", "Design lead", { validFrom: at(-3) }), { ...role("n1", "Late Lee prefers evening calls"), slotKey: "n", predicate: "note" }],
    // Correcting the role closed its old row twice: what Arca believed, and what was true until then.
    history: [role("r1", "Designer", { superseded: true }), role("r2", "Designer", { validTo: at(-3) })],
    owedBy: [promise("p-late", "late", "me", at(-1)), promise("p-other", "late", "soon", at(3))],
    owedTo: [promise("p-later", "me", "late", at(9))],
    events: [{ eventId: "e2", channel: "recording", occurredAt: at(-1), threadId: null, meetingId: "m3", title: "Pilot planning", tldr: "- Agreed the **scope**.\n- Friday it is." },
      { eventId: "e1", channel: "t3", occurredAt: Date.parse("2025-12-30T09:00:00Z"), threadId: "thread-1", title: "Estimate" }],
    links: [{ id: "acme", kind: "org", name: "Acme" }, { id: "proj", kind: "project", name: "Pilot" }],
  };
  const open = async (data: ReturnType<typeof memoryData>, name: RegExp) => {
    render(<App data={data} />);
    await openWiki();
    fireEvent.click(await screen.findByRole("button", { name }));
    return within(screen.getByRole("article"));
  };
  const lines = (page: ReturnType<typeof within>, title: string) =>
    [...page.getByRole("heading", { name: title }).closest("section")!.querySelectorAll("li")].map((row) => [...row.querySelectorAll("span")].map((part) => part.textContent));

  it("says who someone is, what is open between you, and what happened, each said once", async () => {
    const page = await open({ ...memoryData({ index: index() }), memoryEntity: async () => late }, /^Late Lee/);
    expect(await page.findByRole("button", { name: "Acme" })).toBeTruthy();
    expect(page.getByRole("button", { name: "Pilot" })).toBeTruthy();
    expect(page.getByText("Designer until Nov 28")).toBeTruthy();
    expect(page.getAllByText(/Designer until/)).toHaveLength(1);
    expect(lines(page, labels.memoryOpenPromises)).toEqual([
      ["Action p-late", "Owed to me · Overdue · Due Nov 30"], ["Action p-other", "Late Lee → Soon Seo · Due Dec 4"], ["Action p-later", "I owe · Due Dec 10"],
    ]);
    expect(lines(page, labels.memoryRemembered)).toEqual([["Late Lee prefers evening calls", "Chat · Nov 30"]]);
    // A summary is Markdown; the row has its words. Last year's day names its year.
    expect(lines(page, labels.memoryHappened)).toEqual([["Pilot planning", "Recording · Nov 30", "Agreed the scope. Friday it is."], ["Estimate", "Chat · Dec 30, 2025"]]);
  });

  it("opens the recording a promise was made in", async () => {
    const state = index();
    state.promises = [{ ...promise("p-late", "late", "me", at(2)), source: recording }];
    const page = await open({ ...memoryData({ index: state }), memoryEntity: async () => ({ ...late, owedBy: state.promises, owedTo: [] }), localMeetings: {
      list: async () => ({ meetings: [{ id: "m3", createdAt: at(-1), phase: "complete", title: "Pilot planning", tldr: null, provider: null, model: null }], promises: [] }),
      detail: async () => { throw new Error("not used"); }, import: async () => "", retry: async () => "", automatic: async () => true, setAutomatic: async (v: boolean) => v,
    } }, /^Late Lee/);
    fireEvent.click(await page.findByRole("button", { name: /Action p-late/ }));
    expect(page.getByText(/Pilot planning · Nov 30/)).toBeTruthy();
    fireEvent.click(page.getByRole("button", { name: labels.memoryOpenRecording }));
    expect(await screen.findByText(labels.meetingImport)).toBeTruthy();
  });

  it("knows the person using Arca by more than one name", async () => {
    const state = index();
    state.entries.push({ id: "said-me", kind: "person", name: "Me", lastAt: at(0), role: null, org: null });
    state.promises = [promise("p-said", "said-me", "late", at(2))];
    const page = await open({ ...memoryData({ index: state }), memoryEntity: async () => ({ ...late, owedBy: [], owedTo: state.promises }) }, /^Late Lee/);
    expect(await page.findByText("I owe · Due Dec 3")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Me" })).toBeNull();
    expect(searchIndex(state, "me", null).people.map((p) => p.id)).not.toContain("said-me");
  });

  it("says when a page could not be read, under its name, and reads it again", async () => {
    let down = true;
    const page = await open({ ...memoryData({ index: index() }), memoryEntity: async () => { if (down) throw new Error("offline"); return late; } }, /^Late Lee/);
    expect((await page.findByRole("alert")).textContent).toBe(labels.loadError);
    expect(page.getByRole("heading", { name: "Late Lee" })).toBeTruthy();
    down = false;
    fireEvent.click(page.getByRole("button", { name: labels.tryAgain }));
    expect(await page.findByText("Designer until Nov 28")).toBeTruthy();
  });
});
