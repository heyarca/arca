import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { Library } from "../screens/Library";
import { RecentRecordings } from "../screens/MemoryWiki";
import type { MeetingPhase } from "../data/localMeetings";
import { buildSection, dossierOf, promiseGroups, searchIndex, sortedDecisions } from "../data/memory";
import type { MemoryDay, MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise } from "../data/memory";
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
    const { needsYou, rest } = buildSection(index(), "person", NOW);
    expect(needsYou.map((r) => r.id)).toEqual(["late", "soon"]);
    expect(needsYou[0]).toMatchObject({ promiseCount: 2, overdue: true });
    expect(needsYou[1]).toMatchObject({ promiseCount: 1, overdue: false });
    expect(rest.map((r) => r.id)).toEqual(["recent", "older"]);
  });

  it("counts a project's promises from the events they came from", () => {
    const { needsYou, rest } = buildSection(index(), "project", NOW);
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
    const groups = searchIndex(index(), "acme");
    expect(groups.people.map((e) => e.id)).toEqual(["late"]);
    expect(groups.others.map((e) => e.id)).toEqual(["acme"]);
    expect(searchIndex(index(), "friday").decisions.map((d) => d.id)).toEqual(["d-new"]);
    expect(searchIndex(index(), "Billing").others.map((e) => e.id)).toEqual(["topic"]);
  });

  it("maps a Brain person page onto the Living Dossier with chat links and both promise directions", () => {
    const page: MemoryPage = {
      entity: { id: "late", kind: "person", name: "Late Lee" },
      facts: [{ ...decision("c1", "Designer", at(-20)), predicate: "role", subjectId: "late" }],
      history: [],
      owedBy: [promise("p-late", "late", "me", at(-1)), promise("third", "late", "other", at(2))],
      owedTo: [promise("p-later", "me", "late", at(9))],
      events: [{ eventId: "e1", channel: "t3", occurredAt: at(-1), threadId: "thread-1", title: "Pilot planning" }],
      links: [{ id: "acme", kind: "org", name: "Acme" }],
    };
    const dossier = dossierOf(page, "me", { name: "Acme" });
    expect(dossier.person).toMatchObject({ displayName: "Late Lee", affiliation: "Acme", openPromises: 2 });
    expect(dossier.promises.map((p) => [p.id, p.direction])).toEqual([["p-late", "owedToMe"], ["p-later", "owedByMe"]]);
    expect(dossier.conversations[0]).toMatchObject({ threadId: "thread-1", title: "Pilot planning" });
    expect(dossier.facts[0]).toMatchObject({ predicate: "role", value: "Designer", source: "ai" });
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

describe("the Wiki side", () => {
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
    const declaration = page.querySelector(".memory-declaration")!;
    expect(declaration.textContent).toBe("We decided to launch on Monday.");
    expect(declaration.getAttribute("data-struck")).toBe("true");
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

  it("opens a recent recording directly and See all focuses the full library search", async () => {
    const detail = vi.fn(meetings.detail);
    render(<Library data={{ ...memoryData({ index: index() }), localMeetings: { ...meetings, detail } }} relay={null} openProfile={() => {}} startWiki />);
    const recent = within(await screen.findByRole("region", { name: labels.memoryRecentRecordings }));
    expect(await recent.findByRole("button", { name: /Pilot planning.*32.*Ready/i })).toBeTruthy();
    expect(recent.queryByText("Old one")).toBeNull();
    fireEvent.click(recent.getByRole("button", { name: /Weekly sync/ }));
    await waitFor(() => expect(detail).toHaveBeenCalledWith("m1"));
    fireEvent.click(screen.getByRole("button", { name: labels.libraryUiWiki }));
    fireEvent.click(await screen.findByRole("button", { name: labels.memorySeeAll }));
    expect(document.activeElement).toBe(screen.getByPlaceholderText(labels.libraryUiSearchLibrary));
    expect(await screen.findByRole("button", { name: /Old one/ })).toBeTruthy();
  });

  it("lists recordings with their current states", async () => {
    render(<App data={{ ...memoryData({ index: index() }), localMeetings: meetings }} />);
    expect((await screen.findByRole("button", { name: /Pilot planning/ })).textContent).toContain(labels.meetingComplete);
    expect(screen.getByRole("button", { name: new RegExp(labels.meetingUntitled) }).textContent).toContain(labels.meetingTranscribing);
    expect(screen.getByRole("button", { name: /Old one/ })).toBeTruthy();
  });

  it("calls a recent recording Processing only while it is being worked on", async () => {
    const states: Record<MeetingPhase, string> = {
      queued: labels.memoryProcessing, downloading: labels.memoryProcessing, transcribing: labels.memoryProcessing,
      writing: labels.memoryProcessing, saving: labels.memoryProcessing,
      // Where a recording without notes ends.
      transcriptReady: labels.meetingTranscriptReady,
      complete: labels.memoryReady, failed: labels.meetingFailed,
    };
    const row = (await meetings.list()).meetings[0]!;
    const recent = (Object.keys(states) as MeetingPhase[]).map((phase) => ({ ...row, id: phase, title: phase, phase }));
    render(<RecentRecordings api={{ ...meetings, recent: async () => recent }} onOpen={() => {}} />);
    await screen.findByText("queued");
    expect(Object.fromEntries(recent.map(({ title }) =>
      [title, screen.getByText(title).closest("button")!.querySelector(".memory-recording-state")?.textContent]))).toEqual(states);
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
        promises: [promise("p-late", "late", "me", at(-1))], decisions: [decision("d-new", "We decided to launch on Friday.", at(-2))] }), day("2026-11-29", { summary: "Quiet day." })],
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
      ["Monday, November 30, 2026", "Pilot planning · Tax filing"], ["Sunday, November 29, 2026", "Quiet day."], ["Friday, October 2, 2026", "Pilot planning"],
    ]));
    fireEvent.click(list.getByRole("button", { name: /November 30/ }));
    const page = within(screen.getByRole("article"));
    expect(page.getByText("We decided to launch on Friday.").className).toContain("memory-declaration");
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
    expect(await within(page).findByRole("heading", { name: "Episodes" })).toBeTruthy();
    const episodes = within(page).getAllByRole("button", { name: /Pilot planning|Estimate follow-up/ });
    expect(episodes[0]!.textContent).toContain("Pilot planning");
    fireEvent.click(episodes[0]!);
    expect(await screen.findByText(labels.meetingImport)).toBeTruthy();
  });
});
