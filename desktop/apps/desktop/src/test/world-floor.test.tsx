import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MiniArca } from "../components/MiniArca";
import { WorldFloor } from "../components/WorldFloor";
import { World } from "../screens/World";
import type { WorldAgent, WorldDepartment } from "../data/contract";
import { LOT_LIMIT, agentMark, lots, modelPin, modelShort, tool } from "../data/worldAgents";
import { hopFor, officeLayout } from "../data/worldOffice";
import { levelOf, progress, xpForLevel } from "../data/progress";
import { LanguageProvider } from "../strings/language";
import { useChat } from "../data/useChat";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const agent = (id: string, over: Partial<WorldAgent> = {}): WorldAgent => ({
  id, title: `Task ${id}`, model: "claude-opus-5-5", provider: "claudeAgent", role: "builder", status: "working",
  startedAt: new Date(Date.now() - 12 * 60_000).toISOString(), updatedAt: new Date().toISOString(), parentId: null, lastLine: `Last line ${id}`, ...over,
});

describe("what each little Arca wears", () => {
  const cases: [WorldAgent["role"], string[]][] = [
    ["reviewer", ["glasses", "magnifier"]], ["builder", ["pickaxe"]], ["content", ["camera"]], ["researcher", ["book"]], ["ops", ["wrench"]],
  ];
  it.each(cases)("%s: a model pin and its gear", (role, gear) => {
    const { container } = render(<MiniArca agent={agent("b", { role })} />);
    expect([...container.querySelectorAll("[data-gear]")].map((n) => n.getAttribute("data-gear"))).toEqual(gear);
    expect(container.querySelector(".mini-pin svg.provider-logo")).toBeTruthy();
    expect(container.querySelector(".mini-pin-name")?.textContent).toBe("Opus");
  });
  it("builders alternate pickaxe and hammer by id, and nobody else carries one", () => {
    expect(["a", "b"].map((id) => tool({ id, role: "builder" }))).toEqual(["hammer", "pickaxe"]);
    expect(tool({ id: "a", role: "reviewer" })).toBeNull();
  });
  it("poses: approval raises a hand with a ! bubble, failed smokes, done sparkles, idle carries no signal", () => {
    const poses = (status: WorldAgent["status"]) => {
      const { container } = render(<MiniArca agent={agent("p", { status })} />);
      return ["gear-hand", "gear-ask", "gear-smoke", "gear-sparkles"].filter((c) => container.querySelector(`.${c}`));
    };
    expect(poses("approval")).toEqual(["gear-hand", "gear-ask"]);
    expect(poses("failed")).toEqual(["gear-smoke"]);
    expect(poses("done")).toEqual(["gear-sparkles"]);
    expect(poses("idle")).toEqual([]);
    expect(poses("working")).toEqual([]);
  });
  it("model names read short, with the right provider mark", () => {
    expect(modelShort("claude-opus-5-5")).toBe("Opus 5.5");
    expect(modelShort("openai-sub/gpt-6.2-sol")).toBe("GPT-6.2 Sol");
    expect(modelShort("gemini-3-pro")).toBe("Gemini 3 Pro");
    expect(modelPin("openai-sub/gpt-6.2-astra")).toBe("Astra");
    expect(modelPin("claude-haiku-5-5")).toBe("Haiku");
    expect([agentMark({ provider: "claudeAgent", model: "claude-opus-5-5" }), agentMark({ provider: "codex", model: "gpt-6.2-sol" }), agentMark({ provider: "gemini", model: "gemini-3-pro" })])
      .toEqual(["claude", "openai", "googlegemini"]);
  });
});

describe("departments and places", () => {
  it("lines a sub-agent up right after its parent and keeps the busiest department first", () => {
    const floor = lots([
      { id: "quiet", title: "Quiet", agents: [agent("q1", { status: "idle" })] },
      { id: "busy", title: "Busy", agents: [agent("a"), agent("k", { parentId: "a" }), agent("b"), agent("l", { parentId: "ghost" })] },
      { id: "waiting", title: "Waiting", agents: [agent("w", { status: "approval" })] },
      { id: "empty", title: "Empty", agents: [] },
    ]);
    expect(floor.lots.map((l) => l.id)).toEqual(["waiting", "busy", "quiet"]);
    expect(floor.lots[1]!.agents.map((a) => a.id)).toEqual(["a", "k", "b", "l"]);
    expect(floor.lots[0]).toMatchObject({ waiting: 1, working: 0 });
  });
  it("draws at most LOT_LIMIT agents per department and counts the rest", () => {
    const many = Array.from({ length: LOT_LIMIT + 5 }, (_, i) => agent(`m${i}`));
    expect(lots([{ id: "d", title: "D", agents: many }]).lots[0]).toMatchObject({ hidden: 5 });
  });
});

describe("the floor", () => {
  const departments: WorldDepartment[] = [
    { id: "app", title: "Arca app", agents: [
      agent("a1", { title: "Fix sign-in", role: "builder" }),
      agent("a2", { title: "Review the diff", role: "reviewer", model: "gpt-6.2-astra", provider: "codex" }),
      agent("a3", { title: "Ship build 78", role: "ops", status: "approval" }),
      agent("a4", { title: "Broken render", role: "content", status: "failed" }),
    ] },
    { id: "loose", title: null, agents: [agent("l1", { title: "Pricing research", role: "researcher", status: "idle" })] },
  ];
  it("labels every agent, tallies states, pins a banner for approvals and opens a thread on click", () => {
    const open = vi.fn();
    render(<WorldFloor departments={departments} onOpen={open} />);
    const tally = within(screen.getByRole("group", { name: labels.worldFloor }));
    expect(tally.getByText(labels.worldStateWorking).textContent).toContain("2");
    const banner = screen.getByRole("status");
    expect(within(banner).getByText("Ship build 78")).toBeTruthy();
    fireEvent.click(within(banner).getByRole("button"));
    expect(open).toHaveBeenLastCalledWith("a3");
    fireEvent.click(screen.getByRole("button", { name: /^Review the diff, Reviewer, Working, GPT-6\.2 Astra$/ }));
    expect(open).toHaveBeenLastCalledWith("a2");
    expect(screen.getByRole("region", { name: "Arca app" })).toBeTruthy();
    expect(screen.getByRole("region", { name: labels.worldNoProject })).toBeTruthy();
  });
  it("hover shows the title, role, model, elapsed time and last line", () => {
    render(<WorldFloor departments={departments} />);
    fireEvent.pointerEnter(screen.getByRole("button", { name: /^Fix sign-in/ }));
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toContain("Fix sign-in");
    expect(tip.textContent).toContain("Builder · Opus 5.5 · 12 min in");
    expect(tip.textContent).toContain("Last line a1");
    fireEvent.pointerLeave(screen.getByRole("button", { name: /^Fix sign-in/ }));
    expect(screen.queryByRole("tooltip")).toBeNull();
  });
  it("a sample floor is inert: no banner and no click target", () => {
    const open = vi.fn();
    render(<WorldFloor departments={departments} onOpen={open} sample />);
    expect(screen.queryByRole("status")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^Fix sign-in/ }));
    expect(open).not.toHaveBeenCalled();
  });
});

describe("one shared office", () => {
  const two: WorldDepartment[] = [
    { id: "app", title: "Arca app", agents: [agent("a1"), agent("a2", { status: "done" }), agent("a3", { status: "idle" })] },
    { id: "video", title: "Launch video", agents: [agent("v1"), agent("v2", { status: "approval" })] },
  ];
  const zoneOf = (id: string, within_ = document) => {
    const node = within_.querySelector<HTMLElement>(`button[aria-label^="Task ${id},"]`)!;
    const x = Number(node.style.getPropertyValue("--x")), y = Number(node.style.getPropertyValue("--y"));
    return { x, y, zones: [...document.querySelectorAll<HTMLElement>(".zone")].filter((z) => {
      const [l, t, w, h] = [z.style.left, z.style.top, z.style.width, z.style.height].map(parseFloat);
      return x >= l! && x < l! + w! && y >= t! && y < t! + h!;
    }).map((z) => z.getAttribute("aria-label")) };
  };
  it("draws one office with a zone per project, my Arca's spot, a needs-you spot and a coffee corner", () => {
    render(<WorldFloor departments={two} label="Office" />);
    expect(screen.getByRole("group", { name: "Office" })).toBeTruthy();
    expect([...document.querySelectorAll(".zone")].map((z) => z.getAttribute("data-kind"))).toEqual(["captain", "needs", "lounge", "project", "project"]);
    expect(screen.getByRole("region", { name: "Arca app" })).toBeTruthy();
    expect(screen.getByRole("region", { name: "Launch video" })).toBeTruthy();
    expect(screen.getByRole("region", { name: labels.worldMyArca })).toBeTruthy();
    expect(screen.getByRole("region", { name: labels.worldStateApproval })).toBeTruthy();
    expect(screen.getByRole("region", { name: labels.worldLounge })).toBeTruthy();
  });
  it("seats agents at their project's desk and sends the ones waiting for me to the needs-you spot", () => {
    render(<WorldFloor departments={two} />);
    expect(["a1", "a2", "a3"].map((id) => zoneOf(id).zones)).toEqual([["Arca app"], ["Arca app"], ["Arca app"]]);
    expect(zoneOf("v1").zones).toEqual(["Launch video"]);
    expect(zoneOf("v2").zones).toEqual([labels.worldStateApproval]);
    expect(document.querySelectorAll(".desk")).toHaveLength(5);
    expect(document.querySelectorAll(".desk[data-on]")).toHaveLength(2);
  });
  it("keeps zones inside the floor at every width and never beyond it sideways", () => {
    const floor = lots(two).lots;
    for (const width of [320, 375, 520, 760, 1200]) {
      const office = officeLayout(floor, width);
      for (const zone of office.zones) {
        expect(zone.x).toBeGreaterThanOrEqual(0);
        expect(zone.x + zone.w).toBeLessThanOrEqual(width);
        expect(zone.y + zone.h).toBeLessThanOrEqual(office.height);
      }
      for (const seat of Object.values(office.seats)) expect(seat.x + office.cell).toBeLessThanOrEqual(width);
    }
    expect(officeLayout(floor, 375).narrow).toBe(true);
    expect(officeLayout(floor, 1200).narrow).toBe(false);
  });
  it("lets about half of the resting Arcas wander to the coffee corner and back, each on its own clock", () => {
    const resting = Array.from({ length: 12 }, (_, i) => agent(`r${i}`, { status: "idle" }));
    const office = officeLayout(lots([{ id: "d", title: "D", agents: resting }]).lots, 960);
    const visits = Object.values(office.seats).filter((seat) => seat.visit);
    expect(visits.length).toBeGreaterThan(0);
    expect(visits.length).toBeLessThan(12);
    expect(new Set(visits.map((seat) => seat.visit!.delay)).size).toBeGreaterThan(1);
    const { container } = render(<WorldFloor departments={[{ id: "d", title: "D", agents: resting }]} />);
    expect(container.querySelectorAll(".agent-roam[data-visit]")).toHaveLength(visits.length);
  });
  it("a hop is three or four little hops, longer for a longer trip", () => {
    expect(hopFor(60).hops).toBe(3);
    expect(hopFor(400).hops).toBe(4);
    expect(hopFor(400).ms).toBeGreaterThan(hopFor(60).ms);
  });
});

describe("hopping", () => {
  const dept = (status: WorldAgent["status"], extra: WorldAgent[] = []): WorldDepartment[] =>
    [{ id: "app", title: "Arca app", agents: [agent("h1", { status }), agent("h2", { status: "idle" }), ...extra] }];
  const hopping = () => [...document.querySelectorAll("button.agent[data-hopping]")].map((n) => n.getAttribute("aria-label")!.split(",")[0]);
  // unstubAllGlobals also drops setup.ts's jsdom localStorage; put it back.
  afterEach(() => { vi.unstubAllGlobals(); vi.stubGlobal("localStorage", jsdom.window.localStorage); });
  it("hops when its status moves it to a new spot, and not on the floor's first paint", () => {
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    expect(hopping()).toEqual([]);
    rerender(<WorldFloor departments={dept("approval")} />);
    expect(hopping()).toEqual(["Task h1"]);
    const hop = document.querySelector<HTMLElement>("button.agent[data-hopping]")!;
    expect(hop.style.getPropertyValue("--hops")).toMatch(/^[34]$/);
    expect(hop.style.getPropertyValue("--hop-ms")).toMatch(/ms$/);
  });
  it("stays put when the status changes but the spot does not", () => {
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    rerender(<WorldFloor departments={dept("done")} />);
    expect(hopping()).toEqual([]);
  });
  it("sends my Arca to the desk of whoever starts working, then home", () => {
    vi.useFakeTimers();
    const { rerender } = render(<WorldFloor departments={dept("done")} />);
    const arca = () => document.querySelector<HTMLElement>(".captain")!;
    const home = arca().style.getPropertyValue("--x");
    expect(arca().hasAttribute("data-hopping")).toBe(false);
    rerender(<WorldFloor departments={dept("working")} />);
    expect(arca().hasAttribute("data-hopping")).toBe(true);
    expect(arca().style.getPropertyValue("--x")).not.toBe(home);
    act(() => { vi.advanceTimersByTime(5000); });
    expect(arca().style.getPropertyValue("--x")).toBe(home);
  });
  it("a new agent hops in from my Arca", () => {
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    rerender(<WorldFloor departments={dept("working", [agent("h3", { title: "Newcomer" })])} />);
    expect(hopping()).toEqual(["Newcomer"]);
  });
  it("does not hop at all under reduced motion: the agents just stand where they belong", () => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.includes("reduce"), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }));
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    rerender(<WorldFloor departments={dept("approval", [agent("h3")])} />);
    expect(hopping()).toEqual([]);
    expect(document.querySelector(".captain[data-hopping]")).toBeNull();
    expect(document.querySelectorAll(".zone").length).toBeGreaterThan(0);
  });
  it("the stylesheet runs hops and wandering only where motion is allowed", async () => {
    const css = (await import("node:fs")).readFileSync("src/styles/world-floor.css", "utf8");
    const motion = css.slice(css.indexOf("@media (prefers-reduced-motion: no-preference) {\n  /* A hop"));
    expect(motion).toContain("office-hop");
    expect(motion).toContain("office-roam");
    expect(css.slice(0, css.indexOf("@media (prefers-reduced-motion: no-preference) {\n  /* A hop"))).not.toMatch(/animation:\s*office-/);
  });
});

describe("level text", () => {
  it("one level function: the level, the meter and the XP to the next level always agree", () => {
    for (const xp of [0, 1, 99, 100, 101, 299, 300, 1499, 1500, 100000]) {
      const at = levelOf(xp);
      expect(xpForLevel(at.level)).toBeLessThanOrEqual(xp);
      expect(xpForLevel(at.level + 1)).toBeGreaterThan(xp);
      expect(xp + at.toNext).toBe(xpForLevel(at.level + 1));
      expect(at.intoLevel + at.toNext).toBe(at.levelSpan);
    }
    expect(progress({ chats: 14, days: 1, runs: 2, promises: 3 })).toMatchObject({ xp: 265, ...levelOf(265) });
  });
  it("what World shows reads 'Level N' with 'X XP to level N+1' for the same N", async () => {
    const data = fixtureData({ listChatThreads: async () => [], promiseCounts: async () => ({ open: 0, done: 14, broken: 0, snoozed: 0 }) });
    function View() { return <World data={data} chat={useChat(data)} onTry={() => {}} />; }
    await act(async () => { render(<View />); });
    // 14 kept promises = 280 XP: level 2, 20 XP to level 3 (not level 3 with "20 XP to level 3").
    await screen.findByLabelText(labels.worldLevel.replace("{level}", "2"));
    const level = Number(/\d+/.exec(document.querySelector(".world-level-value")!.textContent!)![0]);
    const next = /^(\d[\d,]*) XP to level (\d+)/.exec(document.querySelector(".world-level-next")!.textContent!)!;
    expect(Number(next[2]!)).toBe(level + 1);
    expect(Number(next[1]!.replace(/,/g, ""))).toBe(xpForLevel(level + 1) - Number(/\d+/.exec(document.querySelector(".world-level-xp")!.textContent!)![0]));
  });
});

describe("Korean", () => {
  it("names the project-less department in Korean, never 'No project'", () => {
    expect(catalogs.ko.worldNoProject).toBe("프로젝트 없음");
    expect(catalogs.en.worldNoProject).toBe("No project");
    expect(catalogs.ko.worldLounge).not.toBe(catalogs.en.worldLounge);
  });
  it("the Korean floor shows no English label for any zone", () => {
    localStorage.setItem("appLanguage", "ko");
    render(<LanguageProvider><WorldFloor departments={[{ id: "app", title: "Arca app", agents: [agent("k1", { status: "approval" })] }]} /></LanguageProvider>);
    const names = [...document.querySelectorAll(".zone")].map((z) => z.getAttribute("aria-label"));
    expect(names).toEqual([catalogs.ko.worldMyArca, catalogs.ko.worldStateApproval, catalogs.ko.worldLounge, "Arca app"]);
    expect(document.body.textContent).not.toContain("No project");
  });
  it("a project-less zone reads the Korean label in a Korean floor", () => {
    localStorage.setItem("appLanguage", "ko");
    render(<LanguageProvider><WorldFloor departments={[{ id: "loose", title: null, agents: [agent("k2")] }]} /></LanguageProvider>);
    expect(screen.getByRole("region", { name: catalogs.ko.worldNoProject })).toBeTruthy();
  });
  it("copy written for the office says Arca, never ARCA", () => {
    for (const key of ["worldNoProject", "worldLounge", "worldMyArca", "worldSceneLabel"] as const) {
      expect(catalogs.en[key]).not.toMatch(/ARCA/);
      expect(catalogs.ko[key]).not.toMatch(/ARCA/);
    }
  });
});

describe("World with real agents", () => {
  const view = (worldAgents: (() => Promise<WorldDepartment[]>) | undefined, onOpen = () => {}) => {
    const data = fixtureData({ ...(worldAgents ? { worldAgents } : {}) });
    function View() { return <World data={data} chat={useChat(data)} onTry={() => {}} onOpen={onOpen} />; }
    return render(<View />);
  };
  it("puts the agents in the city and opens their thread", async () => {
    const onOpen = vi.fn();
    await act(async () => { view(async () => [{ id: "app", title: "Arca app", agents: [agent("a1", { title: "Fix sign-in" })] }], onOpen); });
    fireEvent.click(await screen.findByRole("button", { name: /^Fix sign-in/ }));
    expect(onOpen).toHaveBeenCalledWith("a1");
    expect(screen.queryByText(labels.worldEmptyHint)).toBeNull();
    expect(screen.queryByRole("region", { name: `${labels.worldFloorSample} · ${labels.sampleTag}` })).toBeNull();
  });
  it("with no agents my Arca stands alone, a hint says what to do, and the sample floor is tagged", async () => {
    await act(async () => { view(async () => []); });
    expect(await screen.findByText(labels.worldEmptyHint)).toBeTruthy();
    const sample = screen.getByRole("region", { name: `${labels.worldFloorSample} · ${labels.sampleTag}` });
    expect(within(sample).getByText(labels.sampleTag)).toBeTruthy();
    expect(sample.querySelector(".sample-body")!.hasAttribute("inert")).toBe(true);
    expect(document.querySelector(".world-home .captain")).toBeTruthy();
    expect(document.querySelectorAll(".world-home button.agent")).toHaveLength(0);
  });
  it("a host without the route shows the same empty state", async () => {
    await act(async () => { view(undefined); });
    expect(await screen.findByText(labels.worldEmptyHint)).toBeTruthy();
  });
  it("keeps the skills out of World and shows Explore as other Arcas' skill books", async () => {
    await act(async () => { view(undefined); });
    expect(screen.queryByRole("region", { name: "Skills" })).toBeNull();
    const explore = screen.getByRole("region", { name: labels.worldExplore });
    expect(within(explore).getByText(labels.worldExploreDetail)).toBeTruthy();
    expect(explore.querySelectorAll(".world-arca").length).toBeGreaterThanOrEqual(6);
  });
});
