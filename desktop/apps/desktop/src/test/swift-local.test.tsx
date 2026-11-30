import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { fixtureData } from "./fixtures";
import { Day } from "../screens/local/Day";
import type { DayViewData } from "../screens/local/Day";
import { Memory } from "../screens/local/Memory";
import type { MemoryViewData } from "../screens/local/Memory";
import { Condition } from "../screens/local/Condition";
import type { ConditionViewData } from "../screens/local/Condition";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";

/** Catalog keys are flat strings; this keeps test copy typo-resistant at runtime. */
const ui = (name: string) => catalogs.en[`localUi.${name}` as keyof typeof catalogs.en];
const buttonEl = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

function renderWithCatalog(element: React.ReactElement) {
  return render(<LanguageProvider>{element}</LanguageProvider>);
}

beforeAll(() => {
  // jsdom has no 2D context; the graph skips its animation loop without one.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

function fill(template: string, vars: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (_, name) => vars[name] ?? `{${name}}`);
}

const iso = (daysAgo: number, hours: number) => {
  const date = new Date();
  date.setDate(date.getDate() - daysAgo);
  date.setHours(hours, 34, 0, 0);
  return date.toISOString();
};

describe("Day (Swift Mac day tracker page)", () => {
  it("keeps the full page anatomy without pretending the tracker recorded anything", () => {
    renderWithCatalog(<Day />);
    expect(screen.getByText(ui("dayTimeTitle"))).toBeTruthy();
    expect(screen.getByText(ui("dayScreensTitle"))).toBeTruthy();
    expect(screen.getByText(ui("dayWrapUpsTitle"))).toBeTruthy();
    expect(screen.getByText(ui("dayTodaySoFar"))).toBeTruthy();
    // No invented tracked time or snapshot count: dashes and the explicit status.
    expect(screen.getByText(fill(ui("dayTotalOnMac"), { duration: "—" }))).toBeTruthy();
    expect(screen.queryByText(fill(ui("dayTotalOnMac"), { duration: "0 min" }))).toBeNull();
    expect(screen.queryByText(fill(ui("dayScreensCountToday"), { count: "0" }))).toBeNull();
    expect(screen.getByText(ui("dayUnavailableStatus"))).toBeTruthy();
    expect(screen.getByText(ui("dayTrackerOff"))).toBeTruthy();
    const turnOn = buttonEl(ui("dayTurnOn"));
    expect(turnOn.disabled).toBe(true);
    expect(turnOn.getAttribute("aria-description")).toBe(ui("gapTrackerEngine"));
    const wrapUp = buttonEl(ui("dayTrackerOffTurnOn"));
    expect(wrapUp.disabled).toBe(true);
  });

  it("navigates to past days locally and never into the future", () => {
    renderWithCatalog(<Day />);
    const yesterday = new Date();
    yesterday.setDate(yesterday.getDate() - 1);
    const pill = () => document.querySelector<HTMLElement>(".local-ui-title-pill")?.textContent ?? "";
    const todayPill = pill();
    fireEvent.click(screen.getByRole("button", { name: ui("dayPreviousDay") }));
    const expected = new Intl.DateTimeFormat("en-US", { weekday: "long", month: "short", day: "numeric" }).format(yesterday);
    expect(pill()).toBe(expected);
    const next = buttonEl(ui("dayNextDay"));
    expect(next.disabled).toBe(false);
    fireEvent.click(next);
    expect(pill()).toBe(todayPill);
    expect(buttonEl(ui("dayNextDay")).disabled).toBe(true);
  });

  it("renders supplied activity and wrap-ups with their real counts", () => {
    const data: DayViewData = {
      tracker: { enabled: true, permissionNeeded: false, intervalMinutes: 5, digestHour: 21 },
      summaries: [
        { id: "a", appName: "Canvas", minutes: 134, seconds: 134 * 60, lastActiveAt: iso(0, 15) },
        { id: "b", appName: "Workshop", minutes: 92, seconds: 92 * 60, lastActiveAt: iso(0, 14) },
      ],
      snapshots: 6,
      wrapUps: [{ id: "w1", title: "Fictional Rowan project planning", createdAt: iso(1, 15) }],
      message: null,
    };
    renderWithCatalog(<Day data={data} />);
    expect(screen.getByText(fill(ui("dayTotalOnMac"), { duration: "3 h 46 min" }))).toBeTruthy();
    expect(screen.getByText("Canvas")).toBeTruthy();
    expect(screen.getByText("2 h 14 min")).toBeTruthy();
    expect(screen.getByText(fill(ui("dayScreensCountToday"), { count: "6" }))).toBeTruthy();
    expect(screen.getByText("Fictional Rowan project planning")).toBeTruthy();
    expect(screen.getByText(ui("dayRecording"))).toBeTruthy();
    expect(screen.getByText(fill(ui("dayScreenCheckInterval"), { minutes: "5" }))).toBeTruthy();
    const row = screen.getByRole("button", { name: /Fictional Rowan project planning/ }) as HTMLButtonElement;
    expect(row.disabled).toBe(true);
  });
});

describe("Memory (Swift Mac memory graph page)", () => {
  it("states the store is unavailable instead of showing a fabricated empty brain", () => {
    renderWithCatalog(<Memory />);
    expect(screen.getByText(ui("memoryUnavailableTitle"))).toBeTruthy();
    expect(screen.queryByText(ui("memoryEmptyTitle"))).toBeNull();
    expect(screen.getByText(ui("memoryFilterAll"))).toBeTruthy();
    expect(screen.queryByText(`${ui("memoryFilterAll")} 0`)).toBeNull();
    const connect = buttonEl(ui("memoryConnectDots"));
    expect(connect.disabled).toBe(true);
    expect(connect.getAttribute("aria-description")).toBe(ui("gapConnectDots"));
    const search = buttonEl(ui("memorySearch"));
    expect(search.disabled).toBe(true);
  });

  it("opens the search field and clears it on Escape", () => {
    renderWithCatalog(<Memory data={{ nodes: [], edges: [] }} />);
    fireEvent.click(screen.getByRole("button", { name: ui("memorySearch") }));
    const field = screen.getByRole("textbox", { name: ui("memorySearch") });
    fireEvent.change(field, { target: { value: "Mina" } });
    expect((field as HTMLInputElement).value).toBe("Mina");
    fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: ui("memorySearch") })).toBeNull();
  });

  it("filters kinds and shows the selected memory card with working links", () => {
    const data: MemoryViewData = {
      nodes: [
        { id: "n1", label: "Mina reviews the draft by Friday", kind: "insight", createdAt: iso(0, 9), source: "chat",
          text: "Mina reviews the draft by Friday" },
        { id: "n2", label: "Release planning", kind: "session", createdAt: iso(2, 11), source: "session" },
        { id: "n3", label: "Jules works remotely", kind: "fact", createdAt: iso(3, 10), source: "manual" },
      ],
      edges: [{ id: "e1", a: "n1", b: "n2", strength: 0.5 }],
    };
    renderWithCatalog(<Memory data={data} />);
    expect(screen.getByText(`${ui("memoryFilterAll")} 3`)).toBeTruthy();
    expect(screen.getByText(`${ui("memoryKind.fact")} 1`)).toBeTruthy();
    // Select a node through the accessible node list and read the Swift card.
    fireEvent.click(screen.getAllByRole("button", { name: "Mina reviews the draft by Friday" }).at(-1)!);
    const card = screen.getByRole("complementary", { name: "Mina reviews the draft by Friday" });
    expect(within(card).getByText(ui("memoryCardKind"))).toBeTruthy();
    expect(within(card).getAllByText(ui("memoryKind.insight")).length).toBeGreaterThan(0);
    expect(within(card).getAllByText(ui("memorySourceChat")).length).toBeGreaterThan(0);
    // The linked-to row navigates to the other node.
    fireEvent.click(within(card).getByRole("button", { name: "Release planning" }));
    const openCard = screen.getByRole("complementary", { name: "Release planning" });
    // Closing runs through the source's context menu.
    fireEvent.contextMenu(openCard);
    fireEvent.click(screen.getByRole("menuitem", { name: ui("memoryClose") }));
    expect(screen.queryByRole("complementary", { name: "Release planning" })).toBeNull();
    // Kind filters hide their nodes from the accessible list.
    expect(screen.getAllByRole("button", { name: "Jules works remotely" }).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: `${ui("memoryKind.fact")} 1` }));
    expect(screen.queryByRole("button", { name: "Jules works remotely" })).toBeNull();
    expect(screen.getByRole("button", { name: `${ui("memoryKind.fact")} 1` }).getAttribute("data-hidden")).toBe("true");
    // The graph context menu counts real links and offers a local rearrange.
    fireEvent.contextMenu(screen.getByTestId("memory-graph"));
    expect(screen.getByText(fill(ui("memoryLinksCount"), { count: "1" }))).toBeTruthy();
    expect((screen.getByRole("menuitem", { name: ui("memoryRearrange") }) as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole("menuitem", { name: ui("memoryRearrange") }));
    // Forget stays disabled: deleting memories needs the absent store.
    fireEvent.click(screen.getAllByRole("button", { name: "Mina reviews the draft by Friday" }).at(-1)!);
    fireEvent.contextMenu(screen.getByRole("complementary", { name: "Mina reviews the draft by Friday" }));
    const forget = screen.getByRole("menuitem", { name: ui("memoryForget") }) as HTMLButtonElement;
    expect(forget.disabled).toBe(true);
    expect(forget.getAttribute("aria-description")).toBe(ui("gapForget"));
  });
});

describe("Memory wired to the device store through the app shell", () => {
  it("shows the stored graph when the store returns real nodes", async () => {
    const iso = (daysAgo: number, hours: number) => {
      const date = new Date();
      date.setDate(date.getDate() - daysAgo);
      date.setHours(hours, 34, 0, 0);
      return date.toISOString();
    };
    render(<App data={fixtureData({
      memoryGraph: async () => ({
        nodes: [
          { id: "n1", label: "Mina reviews the draft by Friday", kind: "insight", createdAt: iso(0, 9),
            source: "chat", text: "Mina reviews the draft by Friday" },
          { id: "n2", label: "Jules works remotely", kind: "fact", createdAt: iso(3, 10),
            source: "manual", text: "" },
        ],
        edges: [{ id: "e1", nodeA: "n1", nodeB: "n2", strength: 0.5, isInsight: false, insightText: null }],
      }),
    })} />);
    fireEvent.click(await screen.findByRole("button", { name: catalogs.en.memory }));
    // Memory opens as wiki pages; the graph is one switch away.
    fireEvent.click(await screen.findByRole("radio", { name: catalogs.en.memoryWikiGraph }));
    // Real stored nodes replace the unavailable-store notice.
    expect(await screen.findByText(`${ui("memoryFilterAll")} 2`)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "Mina reviews the draft by Friday" }).length).toBeGreaterThan(0);
    expect(screen.queryByText(ui("memoryUnavailableTitle"))).toBeNull();
    // Selecting a node opens the Swift card with its stored fields.
    fireEvent.click(screen.getAllByRole("button", { name: "Mina reviews the draft by Friday" }).at(-1)!);
    const card = screen.getByRole("complementary", { name: "Mina reviews the draft by Friday" });
    expect(within(card).getAllByText(ui("memoryKind.insight")).length).toBeGreaterThan(0);
    expect(within(card).getAllByText(ui("memorySourceChat")).length).toBeGreaterThan(0);
  });

  it("keeps the unavailable notice when the store cannot be read", async () => {
    render(<App data={fixtureData({ memoryGraph: async () => Promise.reject({ kind: "store" }) })} />);
    fireEvent.click(await screen.findByRole("button", { name: catalogs.en.memory }));
    expect(await screen.findByText(catalogs.en.memoryWikiUnavailable)).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: catalogs.en.memoryWikiGraph }));
    expect(await screen.findByText(ui("memoryUnavailableTitle"))).toBeTruthy();
  });
});

describe("Condition (Swift Mac vitals page)", () => {
  it("shows the source's absent states with dashes and one explicit unavailable status", () => {
    renderWithCatalog(<Condition />);
    expect(screen.getAllByText("—").length).toBeGreaterThanOrEqual(4);
    expect(screen.getAllByText(ui("notMeasured")).length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(ui("sleepNoRecord"))).toBeTruthy();
    expect(screen.queryByText("/100")).toBeNull();
    expect(screen.getByText(ui("conditionUnavailableStatus"))).toBeTruthy();
    expect(screen.queryByText(ui("ledgerTitle"))).toBeNull();
    expect(screen.getByText(ui("coachEmpty"))).toBeTruthy();
    expect(screen.getByText(ui("footnote"))).toBeTruthy();
    expect(screen.getByText(ui("phoneSignIn"))).toBeTruthy();
    const open = buttonEl(ui("stepOpen"));
    expect(open.disabled).toBe(true);
    expect(open.getAttribute("aria-description")).toBe(ui("gapOpenLink"));
  });

  it("switches the measurement length locally between one, three, and five minutes", () => {
    renderWithCatalog(<Condition />);
    const three = fill(ui("measureBody"), { duration: fill(ui("measureDurationN"), { minutes: "3" }) });
    expect(screen.getByText(three)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: ui("measure1Min") }));
    expect(screen.getByText(fill(ui("measureBody"), { duration: ui("measureDuration1") }))).toBeTruthy();
    expect(screen.queryByText(three)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: ui("measure5Min") }));
    expect(screen.getByText(fill(ui("measureBody"), { duration: fill(ui("measureDurationN"), { minutes: "5" }) }))).toBeTruthy();
  });

  it("renders supplied vitals with real scores, stages, ledger and coach copy", () => {
    const data: ConditionViewData = {
      enabled: true,
      statusMessage: null,
      phoneLink: { relayedAt: iso(0, 7), phoneSeen: true },
      focusWindows: [{ hour: 9, score: 0.9, minutesObserved: 140 }],
      ledger: { zoneMinutes: 200, absorbed: 4, escalated: 1, loopsClosed: 2, absorbRate: 0.8,
        bestDay: { day: "Tue", minutes: 95 }, delta: { improving: true, percent: 12 } },
      coach: { headline: "Sleep is your lever this week", sleepAdvice: ["Lights out by 11"], focusAdvice: [],
        oneThing: "Protect 9–11am", generatedAt: iso(0, 6) },
      today: {
        scores: { readiness: 72, stress: 30, sleep: 77, drivers: ["Slept 7h 10m"] },
        sleep: { asleepMinutes: 430, bedtime: iso(1, 23), wakeTime: iso(0, 7), deepMinutes: 90, remMinutes: 60, coreMinutes: 280, awakenings: 2 },
        meals: [{ at: iso(0, 12), label: "Bibimbap", calories: 620, proteinGrams: 24, carbsGrams: 80, fatGrams: 18, writtenToHealth: false }],
        loggedCalories: 620,
        burnedCalories: 310,
        healthCalories: null,
        deepMeasures: [{ startedAt: iso(0, 10), seconds: 180, focusDepth: 71, meanHR: 62, minHR: 54, maxHR: 71, hrvSDNN: null, hasBeatIntervalSD: true }],
      },
    };
    renderWithCatalog(<Condition data={data} openLink={() => {}} />);
    expect(screen.getAllByText("72").length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText(ui("tileOutOf100")).length).toBe(3);
    expect(screen.getAllByText(ui("readinessLabel3")).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(ui("ledgerTitle"))).toBeTruthy();
    expect(screen.getByText(fill(ui("ledgerRate"), { percent: "80" }))).toBeTruthy();
    expect(screen.getByText("Bibimbap")).toBeTruthy();
    expect(screen.getByText(fill(ui("mealsBurned"), { cal: "310" }))).toBeTruthy();
    expect(screen.getByText(fill(ui("measureSession"), { time: "10:34 AM", minutes: "3" }))).toBeTruthy();
    expect(screen.getByText(ui("hrvEstimated"))).toBeTruthy();
    expect(screen.getByText(fill(ui("goldenNext"), { label: "09:00–10:00" }))).toBeTruthy();
    expect(screen.getByText(fill(ui("goldenBasis"), { duration: "2h 20m" }))).toBeTruthy();
    expect(screen.getByText(ui("coachTitle"))).toBeTruthy();
    expect(screen.getByText("Sleep is your lever this week")).toBeTruthy();
  });

  it("keeps both catalogs in key parity", () => {
    expect(Object.keys(catalogs.en).sort()).toEqual(Object.keys(catalogs.ko).sort());
  });
});
