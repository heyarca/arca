import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ActionsPlace } from "../screens/ActionsPlace";
import { RecapStory, recapCards } from "../components/actions/RecapStory";
import { UNDO_MS } from "../components/actions/TodoList";
import { SplitPane, clampRatio } from "../components/actions/SplitPane";
import type { ActionsApi, RecapDoc } from "../data/actionsApi";
import type { MemoryIndex, MemoryPromise } from "../data/memory";
import { buildRecap, finishedPeriods, periodId } from "../data/recaps";
import { useChat } from "../data/useChat";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const today = new Date();
const pad = (n: number) => String(n).padStart(2, "0");
const dayOf = (offset: number, from = today) => { const d = new Date(from.getFullYear(), from.getMonth(), from.getDate() + offset); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`; };
const promise = (id: string, extra: Partial<MemoryPromise> = {}): MemoryPromise => ({
  id, action: `Do ${id}`, promisorId: "me", beneficiaryId: "me", projectIds: [], status: "open",
  dueAt: null, dueLocalDate: null, dueTimezone: null, source: null, ...extra,
});
const index = (promises: MemoryPromise[]): MemoryIndex => ({ ownerId: "me", entries: [], promises, decisions: [] });
const noRecaps = { docs: [] as RecapDoc[], unseen: [], seen: new Set<string>(), markSeen: () => {}, fresh: null, dismissFresh: () => {}, enabled: false };
const props = { recaps: noRecaps, onOpenPromise: () => {}, onOpenChat: () => {}, onOpenRuns: () => {}, onOpenMeeting: (() => {}) as (id: string) => void };

function api(over: Partial<ActionsApi> = {}): ActionsApi {
  return {
    asks: async () => [], actOnAsk: async () => {}, addTodo: async () => promise("new"), changePromise: async () => promise("x"),
    kept: async () => [], recaps: async () => [], saveRecap: async () => {}, recapLine: async () => ({ line: null, deferred: false }), ...over,
  };
}
function Place({ data, ...extra }: { data: ReturnType<typeof fixtureData> } & Partial<typeof props>) {
  return <ActionsPlace data={data} chat={useChat(data)} {...props} {...extra} />;
}

beforeEach(() => { localStorage.clear(); });
afterEach(() => { vi.useRealTimers(); });

describe("To-dos", () => {
  it("lists my promises by group with overdue first and a chip that says how late", async () => {
    // A fixed Wednesday: on the last day of a week, tomorrow belongs to Later, not This week.
    const wednesday = new Date(2026, 11, 2, 12);
    vi.useFakeTimers({ shouldAdvanceTime: true, now: wednesday });
    const data = fixtureData({ memoryIndex: async () => index([
      promise("late", { dueLocalDate: dayOf(-2, wednesday), dueTimezone: "UTC" }), promise("tomorrow", { dueLocalDate: dayOf(1, wednesday), dueTimezone: "UTC" }),
    ]), actions: api() });
    render(<Place data={data} />);
    const late = within(await screen.findByRole("region", { name: new RegExp(`^${labels.todoGroupOverdue}, 1`) }));
    expect(late.getByText("Do late")).toBeTruthy();
    expect(late.getByText(labels.todoLateDays.replace("{count}", "2"))).toBeTruthy();
    const tomorrow = within(screen.getByRole("region", { name: new RegExp(`^${labels.todoGroupWeek}, 1`) }));
    expect(tomorrow.getByText(labels.todoDueTomorrow)).toBeTruthy();
  });

  it("checks a row off with a pause for Undo, then writes it once; Undo cancels the write", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const changePromise = vi.fn(async () => promise("x", { status: "done" }));
    const data = fixtureData({ memoryIndex: async () => index([promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC" }), promise("b", { dueLocalDate: dayOf(0), dueTimezone: "UTC" })]),
      actions: api({ changePromise }) });
    render(<Place data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoCheck.replace("{title}", "Do a") }));
    expect(screen.getByText(labels.todoDoneNote)).toBeTruthy();
    expect(changePromise).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.todoUndo }));
    await act(async () => { await vi.advanceTimersByTimeAsync(UNDO_MS + 100); });
    expect(changePromise).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.todoCheck.replace("{title}", "Do b") }));
    await act(async () => { await vi.advanceTimersByTimeAsync(UNDO_MS + 100); });
    expect(changePromise).toHaveBeenCalledTimes(1);
    expect(changePromise).toHaveBeenCalledWith("b", { action: "done" });
  });

  it("snoozes a promise through the daemon and an ask on this Mac", async () => {
    const changePromise = vi.fn(async () => promise("x", { status: "snoozed" }));
    const data = fixtureData({ memoryIndex: async () => index([promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC" })]),
      actions: api({ changePromise, asks: async () => [{ id: "k1", threadId: "t1", messageId: "m", action: "Write the summary", doneWhen: "", quote: "", state: "open", evidence: null, reason: null, dueLocalDate: dayOf(0), createdAt: Date.now(), overdue: false }] }) });
    render(<Place data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoMoreActions.replace("{title}", "Do a") }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.todoSnoozeTomorrow }));
    await waitFor(() => expect(changePromise).toHaveBeenCalledWith("a", { action: "snooze", until: expect.any(Number) }));
    // Arca's own asks wait in a folded group, apart from the person's list.
    expect(screen.queryByText("Write the summary")).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${labels.todoGroupArca}`) }));
    fireEvent.click(await screen.findByRole("button", { name: labels.todoMoreActions.replace("{title}", "Write the summary") }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.todoSnoozeWeek }));
    await waitFor(() => expect(JSON.parse(localStorage.getItem("arcaTodoSnooze") ?? "{}")["a:k1"]).toBeGreaterThan(Date.now()));
    expect(changePromise).toHaveBeenCalledTimes(1);
  });

  it("discards a typed to-do from its menu and keeps the choice off other promises", async () => {
    const changePromise = vi.fn(async () => promise("x"));
    const data = fixtureData({ memoryIndex: async () => index([
      promise("typed", { beneficiaryId: "arca", todo: true, dueLocalDate: dayOf(0), dueTimezone: "UTC" }),
      promise("meeting", { beneficiaryId: "hana", dueLocalDate: dayOf(0), dueTimezone: "UTC" }),
    ]), actions: api({ changePromise }) });
    render(<Place data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoMoreActions.replace("{title}", "Do typed") }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.todoDiscard }));
    await waitFor(() => expect(changePromise).toHaveBeenCalledWith("typed", { action: "discard" }));
    // A promise from a meeting has no discard choice.
    fireEvent.click(await screen.findByRole("button", { name: labels.todoMoreActions.replace("{title}", "Do meeting") }));
    expect(screen.queryByRole("menuitem", { name: labels.todoDiscard })).toBeNull();
    expect(changePromise).toHaveBeenCalledTimes(1);
  });

  it("lists recently completed typed to-dos and reopens one through the daemon", async () => {
    const changePromise = vi.fn(async () => promise("x"));
    const data = fixtureData({
      memoryIndex: async () => index([]),
      actions: api({ changePromise, kept: async () => [
        { id: "k-meeting", action: "Send the deck", closedAt: 2, byUser: true, withId: "hana", withName: "Hana", arca: false, todo: false, source: null },
        { id: "k-typed", action: "Call the bank", closedAt: 1, byUser: true, withId: null, withName: null, arca: false, todo: true, source: null },
      ] }),
    });
    render(<Place data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${labels.todoGroupCompleted}`) }));
    const section = screen.getByRole("region", { name: new RegExp(`^${labels.todoGroupCompleted}`) });
    expect(within(section).getByText("Call the bank")).toBeTruthy();
    expect(within(section).queryByText("Send the deck")).toBeNull();
    fireEvent.click(within(section).getByRole("button", { name: labels.todoReopen }));
    await waitFor(() => expect(changePromise).toHaveBeenCalledWith("k-typed", { action: "reopen" }));
  });

  it("shows a to-do again when it is reopened after completing it in the same visit", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let status: MemoryPromise["status"] = "open";
    const row = () => promise("a", { action: "Call the bank", todo: true, status });
    const changePromise = vi.fn(async (_id: string, change: { action: string }) => {
      status = change.action === "done" ? "done" : change.action === "reopen" ? "open" : status;
      return row();
    });
    const data = fixtureData({
      memoryIndex: async () => index(status === "done" ? [] : [row()]),
      actions: api({ changePromise: changePromise as ActionsApi["changePromise"], kept: async () => status === "done"
        ? [{ id: "a", action: "Call the bank", closedAt: Date.now(), byUser: true, withId: null, withName: null, arca: false, todo: true, source: null }] : [] }),
    });
    render(<Place data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoCheck.replace("{title}", "Call the bank") }));
    await act(async () => { await vi.advanceTimersByTimeAsync(UNDO_MS + 100); });
    await waitFor(() => expect(changePromise).toHaveBeenCalledWith("a", { action: "done" }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${labels.todoGroupCompleted}`) }));
    const section = screen.getByRole("region", { name: new RegExp(`^${labels.todoGroupCompleted}`) });
    fireEvent.click(within(section).getByRole("button", { name: labels.todoReopen }));
    await waitFor(() => expect(changePromise).toHaveBeenCalledWith("a", { action: "reopen" }));
    const check = await screen.findByRole("button", { name: labels.todoCheck.replace("{title}", "Call the bank") });
    expect(check.closest("li")!.getAttribute("data-state")).toBeNull();
    expect((check as HTMLButtonElement).disabled).toBe(false);
  });

  it("adds a to-do with a due day through the quick add", async () => {
    const addTodo = vi.fn(async () => promise("new"));
    render(<Place data={fixtureData({ memoryIndex: async () => index([]), actions: api({ addTodo }) })} />);
    fireEvent.change(await screen.findByRole("textbox", { name: labels.todoAddPlaceholder }), { target: { value: "Call the accountant" } });
    fireEvent.change(screen.getByRole("combobox", { name: labels.todoDueLabel }), { target: { value: "tomorrow" } });
    fireEvent.click(screen.getByRole("button", { name: labels.todoAdd }));
    await waitFor(() => expect(addTodo).toHaveBeenCalledWith({ commandId: expect.any(String), action: "Call the accountant", dueLocalDate: dayOf(1) }));
  });

  it("opens the meeting or chat a promise came from", async () => {
    const onOpenPromise = vi.fn();
    render(<Place data={fixtureData({ memoryIndex: async () => index([promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC" })]), actions: api() })} onOpenPromise={onOpenPromise} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoOpenSource }));
    expect(onOpenPromise).toHaveBeenCalledWith("a");
  });
});

describe("To-do sources", () => {
  const from = { eventId: "e", channel: "recording" as const, occurredAt: Date.now(), threadId: null, meetingId: "m-1", title: "Pricing sync", quote: "I will send it", before: "", after: "" };
  it("shows the meeting a promise came from as a chip that opens that meeting's notes", async () => {
    const onOpenMeeting = vi.fn();
    render(<Place data={fixtureData({ memoryIndex: async () => index([promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: from })]), actions: api() })} onOpenMeeting={onOpenMeeting} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoSourceOpen.replace("{title}", "Pricing sync") }));
    expect(onOpenMeeting).toHaveBeenCalledWith("m-1");
  });
  it("labels a meeting source without a title and keeps a source with no id as plain text", async () => {
    render(<Place data={fixtureData({ memoryIndex: async () => index([
      promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: { ...from, title: null } }),
      promise("b", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: { ...from, meetingId: null, channel: "email", title: "Invoice" } }),
    ]), actions: api() })} onOpenMeeting={() => {}} />);
    expect(await screen.findByRole("button", { name: labels.todoSourceOpen.replace("{title}", labels.todoSourceMeeting) })).toBeTruthy();
    expect(screen.getByText("Invoice")).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.todoSourceOpen.replace("{title}", "Invoice") })).toBeNull();
  });
});

describe("To-do sources without a link", () => {
  const base = { eventId: "e", channel: "recording" as const, occurredAt: Date.now(), threadId: null, meetingId: null, title: "Pricing sync", quote: "", before: "", after: "" };
  it("shows a recording's title as a plain chip when the promise carries no meeting id", async () => {
    render(<Place data={fixtureData({ memoryIndex: async () => index([promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: base })]), actions: api() })} onOpenMeeting={() => {}} />);
    expect(await screen.findByText("Pricing sync")).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.todoSourceOpen.replace("{title}", "Pricing sync") })).toBeNull();
  });
  it("keeps the chip but not the link when the recording was deleted", async () => {
    const onOpenMeeting = vi.fn();
    const meeting = { id: "m-live", createdAt: Date.now(), phase: "complete" as const, title: "Live", tldr: "", provider: null, model: null };
    const data = fixtureData({
      localMeetings: { list: async () => ({ meetings: [meeting], promises: [] }), detail: async () => { throw new Error(); }, import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false },
      memoryIndex: async () => index([
        promise("a", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: { ...base, meetingId: "m-deleted", title: "Deleted sync" } }),
        promise("b", { dueLocalDate: dayOf(0), dueTimezone: "UTC", source: { ...base, meetingId: "m-live", title: "Live sync" } }),
      ]), actions: api(),
    });
    render(<Place data={data} onOpenMeeting={onOpenMeeting} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.todoSourceOpen.replace("{title}", "Live sync") }));
    expect(onOpenMeeting).toHaveBeenCalledWith("m-live");
    expect(screen.getByText("Deleted sync")).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.todoSourceOpen.replace("{title}", "Deleted sync") })).toBeNull();
  });
});

describe("Recaps card", () => {
  const recaps = (docs: RecapDoc[]) => ({ ...noRecaps, docs, enabled: true });
  const day = (extra: Partial<RecapDoc> = {}) => doc({ id: "day-2026-12-09", kind: "day", start: "2026-12-09", end: "2026-12-09", line: "A busy Wednesday.", ...extra });
  it("shows one recap at a time with a Daily / Weekly / Monthly toggle and an empty Monthly state", async () => {
    render(<Place data={fixtureData({ memoryIndex: async () => index([]), actions: api() })} recaps={recaps([day(), doc()])} />);
    expect(await screen.findByText("A busy Wednesday.")).toBeTruthy();
    expect(screen.queryByText("A week of pop-up prep.")).toBeNull();
    fireEvent.click(screen.getByRole("tab", { name: labels.recapKindWeek }));
    expect(screen.getByText("A week of pop-up prep.")).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: labels.recapKindMonth }));
    expect(screen.getByText(labels.recapEmptyMonth)).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: labels.recapKindDay }));
    fireEvent.click(screen.getByText("A busy Wednesday."));
    expect(screen.getByRole("dialog")).toBeTruthy();
  });
});

describe("Actions in the shell", () => {
  it("is named Actions in the nav and opens the split with the divider remembered", async () => {
    render(<App data={fixtureData({ memoryIndex: async () => index([]), actions: api() })} />);
    const nav = within(screen.getByRole("navigation", { name: labels.primaryNavigation }));
    expect(nav.queryByRole("button", { name: "Insights" })).toBeNull();
    fireEvent.click(nav.getByRole("button", { name: "Actions" }));
    expect(await screen.findByRole("heading", { name: labels.todosTitle })).toBeTruthy();
    expect(screen.getByRole("heading", { name: labels.actionsInsightsTitle })).toBeTruthy();
    const divider = screen.getByRole("separator", { name: labels.actionsSplitLabel });
    fireEvent.keyDown(divider, { key: "ArrowRight" });
    expect(divider.getAttribute("aria-valuenow")).toBe("54");
    expect(localStorage.getItem("arcaActionsSplit")).toBe("0.54");
  });

  it("clamps the divider so neither half disappears", () => {
    expect(clampRatio(0)).toBe(0.28);
    expect(clampRatio(1)).toBe(0.72);
    render(<LanguageProvider><SplitPane first={<p>one</p>} second={<p>two</p>} /></LanguageProvider>);
    const divider = screen.getByRole("separator");
    for (let i = 0; i < 20; i++) fireEvent.keyDown(divider, { key: "ArrowLeft" });
    expect(divider.getAttribute("aria-valuenow")).toBe("28");
  });
});

const doc = (extra: Partial<RecapDoc> = {}): RecapDoc => ({
  v: 1, id: "week-2026-W48", kind: "week", start: "2026-11-23", end: "2026-11-29", createdAt: 1, lang: "en",
  stats: { meetings: 6, meetingMinutes: 190, chats: 21, people: 9, kept: 5, made: 8, open: 3, activeDays: 6 },
  people: [{ name: "Hana", count: 4 }, { name: "Leo", count: 3 }], project: { name: "Pop-up", count: 7 },
  quote: { text: "The pop-up opens on December 5.", from: null }, line: "A week of pop-up prep.", ...extra,
});

describe("Recap story", () => {
  it("walks cards with the arrow keys, counts numbers up to their value and closes on Escape", async () => {
    const onClose = vi.fn();
    render(<LanguageProvider><RecapStory doc={doc()} onClose={onClose} /></LanguageProvider>);
    const story = screen.getByRole("dialog");
    expect(recapCards(doc())).toEqual(["intro", "numbers", "people", "project", "kept", "quote", "line", "end"]);
    expect(story.getAttribute("data-card")).toBe("intro");
    fireEvent.keyDown(story, { key: "ArrowRight" });
    expect(story.getAttribute("data-card")).toBe("numbers");
    await waitFor(() => expect(within(story).getByText(labels.recapMeetings).previousElementSibling?.textContent).toBe("6"), { timeout: 3000 });
    fireEvent.keyDown(story, { key: "ArrowRight" });
    expect(within(story).getByText("Hana")).toBeTruthy();
    fireEvent.keyDown(story, { key: "ArrowLeft" });
    expect(story.getAttribute("data-card")).toBe("numbers");
    for (let i = 0; i < 9; i++) fireEvent.keyDown(story, { key: "ArrowRight" });
    expect(story.getAttribute("data-card")).toBe("end");
    expect(within(story).getByRole("button", { name: labels.recapShare })).toBeTruthy();
    fireEvent.keyDown(story, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });

  it("skips cards that have nothing to say and shows the plain line until the engine writes one", () => {
    const sparse = doc({ people: [], project: null, quote: null, line: null, stats: { ...doc().stats, meetings: 0, kept: 0 } });
    expect(recapCards(sparse)).toEqual(["intro", "numbers", "kept", "line", "end"]);
    render(<LanguageProvider><RecapStory doc={sparse} onClose={() => {}} /></LanguageProvider>);
    const story = screen.getByRole("dialog");
    for (let i = 0; i < 3; i++) fireEvent.keyDown(story, { key: "ArrowRight" });
    expect(within(story).getByText(labels.recapLineChats.replace("{chats}", "21"))).toBeTruthy();
  });

  it("autoplays only when motion is allowed", async () => {
    vi.useFakeTimers();
    const query = (reduce: boolean) => vi.spyOn(window, "matchMedia").mockImplementation((q: string) => ({ matches: reduce && q.includes("reduce"), media: q,
      addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList);
    query(true);
    const still = render(<LanguageProvider><RecapStory doc={doc()} onClose={() => {}} /></LanguageProvider>);
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(screen.getByRole("dialog").getAttribute("data-card")).toBe("intro");
    still.unmount();
    query(false);
    render(<LanguageProvider><RecapStory doc={doc()} onClose={() => {}} /></LanguageProvider>);
    await act(async () => { await vi.advanceTimersByTimeAsync(6600); });
    expect(screen.getByRole("dialog").getAttribute("data-card")).toBe("numbers");
    vi.restoreAllMocks();
  });

  it("copies the story as an image and never posts anywhere", async () => {
    const write = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { write } });
    vi.stubGlobal("ClipboardItem", class { constructor(public items: unknown) {} });
    const blob = new Blob(["png"], { type: "image/png" });
    const ctx = new Proxy({}, { get: (_t, name) => name === "measureText" ? () => ({ width: 10 }) : name === "createLinearGradient" ? () => ({ addColorStop() {} }) : () => {}, set: () => true });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => cb(blob));
    render(<LanguageProvider><RecapStory doc={doc()} onClose={() => {}} /></LanguageProvider>);
    const story = screen.getByRole("dialog");
    for (let i = 0; i < 9; i++) fireEvent.keyDown(story, { key: "ArrowRight" });
    fireEvent.click(within(story).getByRole("button", { name: labels.recapShare }));
    expect(await within(story).findByText(labels.recapShared)).toBeTruthy();
    expect(write).toHaveBeenCalledTimes(1);
    delete (globalThis as { ClipboardItem?: unknown }).ClipboardItem;
  });
});

describe("Recap generation", () => {
  const now = new Date(2026, 11, 2, 9);
  it("names the periods that just finished", () => {
    const periods = finishedPeriods(now);
    expect(periods.map((p) => [p.kind, p.start, p.end, p.id])).toEqual([
      ["day", "2026-12-01", "2026-12-01", "day-2026-12-01"],
      ["week", "2026-11-23", "2026-11-29", "week-2026-W48"],
      ["month", "2026-11-01", "2026-11-30", "month-2026-11"],
    ]);
    expect(periodId("week", "2026-12-28")).toBe("week-2026-W53");
    expect(periodId("week", "2027-01-04")).toBe("week-2027-W01");
  });

  it("builds a recap from meetings, chats, days and kept promises, or nothing for an empty period", () => {
    const [, week] = finishedPeriods(now);
    const at = (d: number, h = 10) => new Date(2026, 10, d, h).getTime();
    const built = buildRecap(week!, {
      meetings: [
        { id: "m1", createdAt: at(24), phase: "complete", title: "Pop-up sync", tldr: "We settled the opening date.", durationMs: 30 * 60_000, people: ["Hana", "Leo"], projects: ["Pop-up"], provider: null, model: null },
        { id: "m2", createdAt: at(25), phase: "complete", title: null, tldr: null, durationMs: 60 * 60_000, people: ["Hana"], projects: ["Pop-up"], provider: null, model: null },
        { id: "old", createdAt: at(10), phase: "complete", title: "Old", tldr: null, provider: null, model: null },
      ],
      threads: [{ at: at(26), project: "Pop-up" }, { at: at(27), project: null }, { at: at(2), project: "Elsewhere" }],
      days: [], index: index([promise("open1", { source: { eventId: "e", channel: "recording", occurredAt: at(24), threadId: null, title: null, quote: "", before: "", after: "" } })]),
      kept: [{ id: "k", action: "Send the deck", closedAt: at(26), byUser: true, withId: "hana", withName: "Hana", arca: false, source: null }],
    }, "en", now)!;
    expect(built.id).toBe("week-2026-W48");
    expect(built.stats).toMatchObject({ meetings: 2, meetingMinutes: 90, chats: 2, kept: 1, open: 1, activeDays: 4 });
    expect(built.people[0]).toEqual({ name: "Hana", count: 3 });
    expect(built.project).toEqual({ name: "Pop-up", count: 3 });
    expect(built.quote).toEqual({ text: "We settled the opening date.", from: "Pop-up sync" });
    expect(buildRecap(week!, { meetings: [], threads: [], days: [], kept: [], index: null }, "en", now)).toBeNull();
  });

  it("writes finished recaps once, tells the shell about the newest, and fills the engine's line afterwards", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date(2026, 11, 2, 9));
    const saved: RecapDoc[] = [];
    const recapLine = vi.fn(async () => ({ line: "A calm week.", deferred: false }));
    const at = new Date(2026, 10, 25, 10).getTime();
    const data = fixtureData({
      localMeetings: { list: async () => ({ meetings: [{ id: "m", createdAt: at, phase: "complete", title: "Sync", tldr: "Settled it.", provider: null, model: null }], promises: [] }),
        detail: async () => { throw new Error(); }, import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false },
      memoryIndex: async () => index([]),
      actions: api({ saveRecap: async (d) => { saved.push(d); }, recapLine }),
    });
    const { useRecaps } = await import("../data/recaps");
    const notified: string[] = [];
    function Probe() {
      const recaps = useRecaps(data, "en", (d) => notified.push(d.id));
      return <ul>{recaps.docs.map((d) => <li key={d.id}>{`${d.id}|${d.line ?? ""}`}</li>)}<li>{`unseen ${recaps.unseen.length}`}</li></ul>;
    }
    render(<Probe />);
    await waitFor(() => expect(screen.getByText("week-2026-W48|A calm week.")).toBeTruthy());
    expect(notified).toEqual(["month-2026-11"]);
    expect(saved.filter((d) => d.id === "week-2026-W48").map((d) => d.line)).toEqual([null, "A calm week."]);
    expect(saved.some((d) => d.id === "day-2026-12-01")).toBe(false);
    expect(screen.getByText("unseen 2")).toBeTruthy();
  });

  it("counts only the latest recap of each kind as unread, since older ones cannot be opened", async () => {
    const { useRecaps } = await import("../data/recaps");
    const newest = doc({ id: "day-2026-12-09", kind: "day", start: "2026-12-09", end: "2026-12-09" });
    const older = doc({ id: "day-2026-12-08", kind: "day", start: "2026-12-08", end: "2026-12-08" });
    const data = fixtureData({ memoryIndex: async () => index([]), actions: api({ recaps: async () => [older, newest, doc()].map((d) => ({ id: d.id, doc: d })) }) });
    function Probe() {
      const recaps = useRecaps(data, "en");
      return <p>{`unseen ${recaps.unseen.map((d) => d.id).join(",")}`}</p>;
    }
    render(<Probe />);
    await waitFor(() => expect(screen.getByText(/^unseen day-2026-12-09,week-2026-W48$/)).toBeTruthy());
  });
});
