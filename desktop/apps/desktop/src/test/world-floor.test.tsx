import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { MiniArca } from "../components/MiniArca";
import { WorldFloor } from "../components/WorldFloor";
import { World } from "../screens/World";
import type { WorldAgent, WorldDepartment } from "../data/contract";
import { COLUMNS, LOT_LIMIT, agentMark, lots, modelPin, modelShort, placeAgents, tool, yardRows } from "../data/worldAgents";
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
  it("keeps a slot while the zone stays, moves finished agents to the bench, and fills the lowest free slot", () => {
    const [a, b, c] = [agent("a"), agent("b"), agent("c")];
    const first = placeAgents([a, b, c]);
    expect(first).toEqual({ a: { zone: "desk", index: 0 }, b: { zone: "desk", index: 1 }, c: { zone: "desk", index: 2 } });
    const next = placeAgents([a, { ...b, status: "idle" }, c], first);
    expect(next.a).toEqual(first.a);
    expect(next.c).toEqual(first.c);
    expect(next.b).toEqual({ zone: "lounge", index: 0 });
    expect(placeAgents([a, c, agent("d")], next).d).toEqual({ zone: "desk", index: 1 });
    expect(yardRows(placeAgents(Array.from({ length: COLUMNS + 1 }, (_, i) => agent(`x${i}`)), {}), COLUMNS)).toMatchObject({ deskRows: 2, loungeRows: 0 });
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
    expect(screen.getByRole("region", { name: labels.projectScratch })).toBeTruthy();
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
    expect(document.querySelector(".world-scene .w-pet")).toBeTruthy();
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
