import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { Library } from "../screens/Library";
import { buildSection, dossierOf, promiseGroups, searchIndex, sortedDecisions, specialEpisodeKind } from "../data/memory";
import type { MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise } from "../data/memory";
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
  it("marks a small set of memorable episode types deterministically", () => {
    const shape = { decisions: [], promises: [], people: [] };
    expect(specialEpisodeKind({ eventId: "found", channel: "t3", occurredAt: NOW.getTime(), threadId: "t", title: "Company founding", tldr: null }, shape)).toBe("founding");
    expect(specialEpisodeKind({ eventId: "deal", channel: "t3", occurredAt: NOW.getTime(), threadId: "t", title: "Signed contract", tldr: null }, shape)).toBe("deal");
    expect(specialEpisodeKind({ eventId: "quiet", channel: "t3", occurredAt: NOW.getTime(), threadId: "t", title: "A chat", tldr: null }, { ...shape, decisions: [decision("d", "Launch", NOW.getTime())] })).toBe("moment");
    expect(specialEpisodeKind({ eventId: "plain", channel: "t3", occurredAt: NOW.getTime(), threadId: "t", title: "A chat", tldr: null }, shape)).toBeNull();
  });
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

describe("Memory screen", () => {
  it("shows the segments in order with Needs you pinned and the promise count", async () => {
    render(<App data={memoryData({ index: index() })} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
    const tabs = await screen.findAllByRole("tab");
    expect(tabs.map((tab) => tab.textContent)).toEqual([labels.memoryPeople, labels.memoryProjects, labels.memoryWritings, labels.memoryBiography]);
    const pinned = (await screen.findByRole("heading", { name: labels.memoryNeedsYou })).closest("section")!;
    expect(within(pinned).getAllByRole("button").map((b) => b.querySelector(".memory-row-title")?.textContent)).toEqual(["Late Lee", "Soon Seo"]);
    expect(within(pinned).getByText("2 promises").getAttribute("data-overdue")).toBe("true");
    expect(screen.queryByText("Billing")).toBeNull();
  });

  it("reads decisions as declarations and strikes the replaced one through with a link forward", async () => {
    render(<App data={memoryData({ index: index() })} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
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
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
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
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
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
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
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

  it("opens recordings from Memory with their current states", async () => {
    render(<App data={{ ...memoryData({ index: index() }), localMeetings: meetings }} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
    fireEvent.click(await screen.findByRole("button", { name: labels.recordings }));
    expect((await screen.findByRole("button", { name: /Pilot planning/ })).textContent).toContain(labels.meetingComplete);
    expect(screen.getByRole("button", { name: new RegExp(labels.meetingUntitled) }).textContent).toContain(labels.meetingTranscribing);
    expect(screen.getByRole("button", { name: /Old one/ })).toBeTruthy();
  });

  it("reports a failed recordings list and distinguishes failed recordings", async () => {
    const open = async () => {
      fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
      fireEvent.click(await screen.findByRole("button", { name: labels.recordings }));
    };
    const list = vi.fn(async () => { throw new Error("unavailable"); });
    const view = render(<App data={{ ...memoryData({ index: index() }), localMeetings: { ...meetings, list } }} />);
    await open();
    expect((await screen.findByRole("alert")).textContent).toBe(labels.meetingLoadError);
    expect(screen.queryByText(labels.meetingNoRecordings)).toBeNull();
    view.unmount();
    const row = (await meetings.list()).meetings[0]!;
    render(<App data={{ ...memoryData({ index: index() }), localMeetings: { ...meetings, list: async () => ({ meetings: [{ ...row, phase: "failed" as const }], promises: [] }) } }} />);
    await open();
    expect((await screen.findByRole("button", { name: /Pilot planning/ })).textContent).toContain(labels.meetingFailed);
  });

  it("lists only the user's own writings", async () => {
    const data = { ...memoryData({ index: index() }), memoryWritings: async () => ({ writings: [{ ...decision("w1", "My plan for the week", at(-1)), predicate: "note" as const, provenance: "user" as const }] }) };
    render(<App data={data} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryWritings }));
    fireEvent.click(await screen.findByRole("button", { name: /My plan for the week/ }));
    expect((await within(screen.getByRole("article")).findByText("My plan for the week")).className).toBe("memory-writing");
  });

  it("shows Biography as day cards, newest first, and writes a missing day once", async () => {
    const summarized: string[] = [];
    const days = [
      { day: "2026-11-30", key: "k2", summary: null, episodes: [{ eventId: "e1", channel: "t3" as const, occurredAt: at(-1), threadId: "thread-1", title: "Pilot planning" }],
        people: [{ id: "late", name: "Late Lee" }], promises: [promise("p-late", "late", "me", at(-1))], decisions: [decision("d-new", "We decided to launch on Friday.", at(-2))] },
      { day: "2026-11-29", key: "k1", summary: "Quiet day.", episodes: [{ eventId: "e0", channel: "recording" as const, occurredAt: at(-2), threadId: null, meetingId: "m1", title: "Weekly sync" }],
        people: [], promises: [], decisions: [] },
    ];
    const data = { ...memoryData({ index: index() }),
      memoryDays: async (before: string | null) => ({ days: before ? [] : days }),
      summarizeDay: async (day: string) => { summarized.push(day); return { generated: true, summary: "I met Late and promised the estimate." }; } };
    render(<App data={data} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryBiography }));
    await screen.findByText("Quiet day.");
    const titles = Array.from(document.querySelectorAll(".memory-day-title")).map((h) => h.textContent ?? "");
    expect(titles).toHaveLength(2);
    expect(titles[0]).toContain("30");
    expect(titles[1]).toContain("29");
    expect(await screen.findByText("I met Late and promised the estimate.")).toBeTruthy();
    expect(screen.getByText("Quiet day.")).toBeTruthy();
    expect(summarized).toEqual(["2026-11-30"]);
    expect(screen.getByText("We decided to launch on Friday.").className).toContain("memory-declaration");
    fireEvent.click(screen.getByRole("button", { name: "Late Lee" }));
    expect(await screen.findByRole("article")).toBeTruthy();
  });

  it("schedules only visible days, one at a time, and leaves an empty result alone", async () => {
    const observers: { nodes: Set<Element>; emit: (nodes: Element[]) => void }[] = [];
    class Observer {
      nodes = new Set<Element>();
      constructor(cb: (entries: { target: Element; isIntersecting: boolean }[]) => void) {
        observers.push({ nodes: this.nodes, emit: (nodes) => cb(nodes.map((target) => ({ target, isIntersecting: true }))) });
      }
      observe(node: Element) { this.nodes.add(node); }
      disconnect() { this.nodes.clear(); }
    }
    const original = Object.getOwnPropertyDescriptor(globalThis, "IntersectionObserver");
    Object.defineProperty(globalThis, "IntersectionObserver", { configurable: true, value: Observer });
    try {
      const days = ["2026-11-30", "2026-11-29", "2026-11-28"].map((day) => ({
        day, key: day, summary: null, episodes: [{ eventId: day, channel: "t3" as const, occurredAt: at(-1), threadId: day, title: null }], people: [], promises: [], decisions: [],
      }));
      let complete!: () => void;
      const pending = new Promise<void>((resolve) => { complete = resolve; });
      const summarizeDay = vi.fn(async (day: string) => {
        if (day === days[0]!.day) { await pending; return { generated: false }; }
        return { generated: true, summary: "Second visible day." };
      });
      render(<App data={{ ...memoryData({ index: index() }), memoryDays: async () => ({ days }), summarizeDay }} />);
      fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
      fireEvent.click(await screen.findByRole("tab", { name: labels.memoryBiography }));
      await waitFor(() => expect(observers.some((o) => o.nodes.size === 3)).toBe(true));
      const observer = observers.find((o) => o.nodes.size === 3)!;
      const visible = Array.from(observer.nodes).slice(0, 2);
      expect(summarizeDay).not.toHaveBeenCalled();
      await act(async () => observer.emit(visible));
      expect(summarizeDay.mock.calls.map(([day]) => day)).toEqual([days[0]!.day]);
      await act(async () => complete());
      await screen.findByText("Second visible day.");
      await act(async () => observer.emit(visible));
      expect(summarizeDay.mock.calls.map(([day]) => day)).toEqual(days.slice(0, 2).map((d) => d.day));
    } finally {
      if (original) Object.defineProperty(globalThis, "IntersectionObserver", original);
      else Reflect.deleteProperty(globalThis, "IntersectionObserver");
    }
  });

  it("lists a person's episodes newest first and opens the meeting in Library", async () => {
    const data = { ...memoryData({ index: index() }), localMeetings: meetings };
    data.memoryEntity = async (id: string) => ({ entity: { id, kind: "person", name: "Late Lee" }, facts: [], history: [], owedBy: [], owedTo: [], links: [],
      events: [
        { eventId: "e2", channel: "recording", occurredAt: at(-1), threadId: null, meetingId: "m3", title: "Pilot planning", tldr: "Agreed the pilot scope." },
        { eventId: "e1", channel: "t3", occurredAt: at(-5), threadId: "thread-1", title: "Estimate follow-up" },
      ] });
    render(<App data={data} />);
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.memory }));
    fireEvent.click(await screen.findByRole("button", { name: /^Late Lee/ }));
    const page = screen.getByRole("article");
    expect(await within(page).findByRole("heading", { name: "Episodes" })).toBeTruthy();
    const episodes = within(page).getAllByRole("button", { name: /Pilot planning|Estimate follow-up/ });
    expect(episodes[0]!.textContent).toContain("Pilot planning");
    fireEvent.click(episodes[0]!);
    expect(await screen.findByText(labels.meetingImport)).toBeTruthy();
  });
});
