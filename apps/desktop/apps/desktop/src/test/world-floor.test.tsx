import { readFileSync } from "node:fs";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MiniArca } from "../components/MiniArca";
import { plain } from "../components/WorldAgentChat";
import { WorldFloor } from "../components/WorldFloor";
import { World } from "../screens/World";
import type { ChatThread, DesktopData, WorldAgent, WorldDepartment } from "../data/contract";
import { LOT_LIMIT, agentMark, lots, modelPin, modelShort, tool } from "../data/worldAgents";
import { clampView, DESK, fitView, hopFor, officePlan, zoomAt } from "../data/worldOffice";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const agent = (id: string, over: Partial<WorldAgent> = {}): WorldAgent => ({
  id, title: `Task ${id}`, model: "claude-opus-5-5", provider: "claudeAgent", role: "builder", status: "working",
  startedAt: new Date(Date.now() - 12 * 60_000).toISOString(), updatedAt: new Date().toISOString(), parentId: null, lastLine: `Last line ${id}`, ...over,
});
const at = new Date().toISOString();
const threadOf = (id: string, markdowns: [ChatThread["messages"][number]["role"], string][]): ChatThread =>
  ({ id, title: id, createdAt: at, updatedAt: at, messages: markdowns.map(([role, markdown], i) => ({ id: `${id}-${i}`, role, markdown, createdAt: at })) });
const reduced = (on: boolean) => vi.stubGlobal("matchMedia", (query: string) => ({
  matches: on && query.includes("reduce"), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {},
}));
// unstubAllGlobals also drops setup.ts's jsdom localStorage (Node 26); put it back.
afterEach(() => { vi.unstubAllGlobals(); vi.stubGlobal("localStorage", jsdom.window.localStorage); vi.useRealTimers(); });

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
  it("model names read short, with the right provider mark", () => {
    expect(modelShort("claude-opus-5-5")).toBe("Opus 5.5");
    expect(modelShort("openai-sub/gpt-6.2-sol")).toBe("GPT-6.2 Sol");
    expect(modelPin("openai-sub/gpt-6.2-astra")).toBe("Astra");
    expect([agentMark({ provider: "claudeAgent", model: "claude-opus-5-5" }), agentMark({ provider: "codex", model: "gpt-6.2-sol" })]).toEqual(["claude", "openai"]);
  });
});

describe("departments", () => {
  it("lines a sub-agent up right after its parent and keeps the busiest department first", () => {
    const floor = lots([
      { id: "quiet", title: "Quiet", agents: [agent("q1", { status: "idle" })] },
      { id: "busy", title: "Busy", agents: [agent("a"), agent("k", { parentId: "a" }), agent("b"), agent("l", { parentId: "ghost" })] },
      { id: "waiting", title: "Waiting", agents: [agent("w", { status: "approval" })] },
      { id: "empty", title: "Empty", agents: [] },
    ]);
    expect(floor.lots.map((l) => l.id)).toEqual(["waiting", "busy", "quiet"]);
    expect(floor.lots[1]!.agents.map((a) => a.id)).toEqual(["a", "k", "b", "l"]);
  });
  it("draws at most LOT_LIMIT agents per department and counts the rest", () => {
    const many = Array.from({ length: LOT_LIMIT + 5 }, (_, i) => agent(`m${i}`));
    expect(lots([{ id: "d", title: "D", agents: many }]).lots[0]).toMatchObject({ hidden: 5 });
  });
});

describe("the office plan", () => {
  const two: WorldDepartment[] = [
    { id: "app", title: "Arca app", agents: [agent("a1"), agent("a2", { status: "done" }), agent("a3", { status: "idle" }), agent("a4", { status: "approval" })] },
    { id: "video", title: "Launch video", agents: [agent("v1"), agent("v2", { status: "failed" })] },
  ];
  const plan = () => officePlan(lots(two).lots);
  const inside = (spot: { x: number; y: number }, box: { x: number; y: number; w: number; d: number }) =>
    spot.x >= box.x && spot.x <= box.x + box.w && spot.y >= box.y && spot.y <= box.y + box.d;
  it("gives every project a room and seats its agents at desks inside it, waiting ones included", () => {
    const office = plan();
    expect(office.rooms.map((r) => r.id).sort()).toEqual(["app", "video"]);
    const room = (id: string) => office.rooms.find((r) => r.id === id)!;
    for (const id of ["a1", "a2", "a4"]) { expect(office.spots[id]).toMatchObject({ at: "desk", room: "app" }); expect(inside(office.spots[id]!, room("app"))).toBe(true); }
    for (const id of ["v1", "v2"]) expect(inside(office.spots[id]!, room("video"))).toBe(true);
    expect(room("app").waiting).toBe(true);
    // One desk per drawn agent (a resting one leaves its desk empty); my Arca's desk is separate.
    expect(office.desks.map((d) => d.id).sort()).toEqual(["a1", "a2", "a3", "a4", "v1", "v2"]);
    expect(office.desks.filter((d) => d.on).map((d) => d.id).sort()).toEqual(["a1", "v1"]);
  });
  it("sends resting agents to the lounge and keeps my Arca's desk by the door, outside every room", () => {
    const office = plan();
    expect(office.spots.a3).toMatchObject({ at: "lounge", room: null });
    expect(inside(office.spots.a3!, office.lounge)).toBe(true);
    expect(office.rooms.some((r) => inside(office.captain, r))).toBe(false);
    expect(office.captain.y).toBeGreaterThan(Math.max(...office.rooms.map((r) => r.y + r.d)));
  });
  it("keeps rooms, desks and the lounge apart and inside the floor", () => {
    const office = officePlan(lots(Array.from({ length: 6 }, (_, i) => ({ id: `p${i}`, title: `P${i}`, agents: [agent(`x${i}`), agent(`y${i}`)] }))).lots);
    const boxes = [...office.rooms.map((r) => ({ x: r.x, y: r.y, w: r.w, d: r.d })), office.lounge];
    for (const box of boxes) {
      expect(box.x).toBeGreaterThanOrEqual(0); expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.x + box.w).toBeLessThanOrEqual(office.width); expect(box.y + box.d).toBeLessThanOrEqual(office.depth);
    }
    for (const [i, a] of boxes.entries()) for (const b of boxes.slice(i + 1)) {
      expect(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.d <= b.y || b.y + b.d <= a.y).toBe(true);
    }
    for (const desk of office.desks) expect(office.rooms.some((r) => inside(desk, r) && inside({ x: desk.x + DESK.w, y: desk.y + DESK.d }, r))).toBe(true);
  });
  it("fits the whole office in the window and zooms about the pointer within limits", () => {
    const office = plan();
    const fit = fitView(office, 1200, 800);
    expect(fit.min).toBeLessThan(fit.zoom);
    expect(fit.max).toBeGreaterThan(fit.zoom);
    const near = zoomAt(fit, 100, { x: 200, y: 0 }, fit);
    expect(near.zoom).toBe(fit.max);
    expect(zoomAt(fit, 0.001, { x: 0, y: 0 }, fit).zoom).toBe(fit.min);
    // The point under the pointer stays put: (200 - x) / zoom is the same before and after.
    expect((200 - near.x) / near.zoom).toBeCloseTo((200 - fit.x) / fit.zoom);
    expect(clampView({ x: 5000, y: -5000, zoom: 1 }, 1200, 800)).toEqual({ x: 600, y: -400, zoom: 1 });
  });
  it("a hop is three or four little hops, longer for a longer trip", () => {
    expect(hopFor(60).hops).toBe(3);
    expect(hopFor(400).hops).toBe(4);
    expect(hopFor(400).ms).toBeGreaterThan(hopFor(60).ms);
  });
});

describe("the floor on screen", () => {
  const departments: WorldDepartment[] = [
    { id: "app", title: "Arca app", agents: [
      agent("a1", { title: "Fix sign-in" }),
      agent("a2", { title: "Review the diff", role: "reviewer", model: "gpt-6.2-astra", provider: "codex" }),
      agent("a3", { title: "Ship build 78", role: "ops", status: "approval" }),
    ] },
    { id: "loose", title: null, agents: [agent("l1", { title: "Pricing research", role: "researcher", status: "idle" })] },
  ];
  it("names every room and agent, beacons the ones waiting, and tallies only working and waiting", () => {
    render(<WorldFloor departments={departments} label="World" />);
    expect(screen.getByRole("group", { name: "World" })).toBeTruthy();
    expect(screen.getByRole("region", { name: "Arca app" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Review the diff, Reviewer, Working, GPT-6\.2 Astra$/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Ship build 78/ })).toBeTruthy();
    expect([...document.querySelectorAll(".iso-badge .beacon")].map((n) => [n.parentElement!.getAttribute("data-for"), n.getAttribute("data-kind")])).toEqual([["a3", "approval"]]);
    const tally = within(screen.getByRole("group", { name: labels.worldFloor }));
    expect(tally.getByText(labels.worldStateWorking).textContent).toContain("2");
    expect(tally.getByText(labels.worldStateApproval).textContent).toContain("1");
    expect(tally.queryByText(labels.worldStateIdle)).toBeNull();
  });
  it("draws no page title, no level, no XP meter and no streak", () => {
    render(<WorldFloor departments={departments} />);
    expect(screen.queryByRole("heading")).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(document.body.textContent).not.toMatch(/Level|XP|streak/i);
  });
  it("a room without a project is named for screen readers but shows no label, and a Korean floor never says 'No project'", () => {
    localStorage.setItem("appLanguage", "ko");
    render(<LanguageProvider><WorldFloor departments={departments} /></LanguageProvider>);
    const loose = screen.getByRole("region", { name: catalogs.ko.worldNoProject });
    expect(loose.textContent).toBe("");
    expect(document.body.textContent).not.toContain("No project");
    expect(document.body.textContent).not.toMatch(/ARCA/);
    expect(catalogs.ko.worldNoProject).toBe("프로젝트 없음");
  });
  it("shows the model pin only on hover", () => {
    render(<WorldFloor departments={departments} />);
    expect(document.querySelector(".badge-pin")).toBeNull();
    fireEvent.pointerEnter(screen.getByRole("button", { name: /^Review the diff/ }));
    expect(document.querySelector(".badge-pin")?.textContent).toBe("Astra");
    fireEvent.pointerLeave(screen.getByRole("button", { name: /^Review the diff/ }));
    expect(document.querySelector(".badge-pin")).toBeNull();
  });
  it("draws a dashed line between two agents that overlap", () => {
    const { container } = render(<WorldFloor departments={departments} overlaps={[{ threads: ["a1", "a2"], kind: "file", files: ["x.ts"] }]} />);
    expect(container.querySelector('.overlap-lines line[data-overlap="a1:a2"]')).toBeTruthy();
    expect(screen.getByRole("button", { name: /Fix sign-in.*Overlaps with Review the diff/ })).toBeTruthy();
  });
});

describe("clicking an Arca opens its chat window", () => {
  const departments: WorldDepartment[] = [{ id: "app", title: "Arca app", agents: [
    agent("t1", { title: "Fix sign-in", status: "working" }), agent("t2", { title: "Write docs", status: "done" }),
  ] }];
  const chatData = (over: Partial<DesktopData> = {}) => fixtureData({
    readChatThread: async (id: string) => threadOf(id, [["user", "Please fix it"], ["assistant", "Looking at **auth.ts** now."], ["user", "thanks"], ["assistant", "Found the `refresh` bug.\n\n```ts\ncode\n```"]]),
    ...over,
  });
  it("shows the title, status and last three messages as plain lines, and closes with Esc or the empty floor", async () => {
    const onOpen = vi.fn();
    render(<WorldFloor departments={departments} data={chatData()} onOpen={onOpen} label="World" />);
    const arca = screen.getByRole("button", { name: /^Fix sign-in/ });
    fireEvent.click(arca);
    const chat = within(await screen.findByRole("dialog", { name: "Fix sign-in" }));
    expect(chat.getByText(new RegExp(labels.worldStateWorking))).toBeTruthy();
    await waitFor(() => expect(chat.getAllByRole("listitem")).toHaveLength(3));
    expect(chat.getByText("Looking at auth.ts now.")).toBeTruthy();
    expect(chat.getByText("Found the refresh bug.")).toBeTruthy();
    expect(chat.queryByText("Please fix it")).toBeNull();
    fireEvent.click(chat.getByRole("button", { name: labels.worldOpenThread }));
    expect(onOpen).toHaveBeenCalledWith("t1");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(arca);
    expect(await screen.findByRole("dialog")).toBeTruthy();
    fireEvent.click(screen.getByRole("group", { name: "World" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
  it("sends a line into a resting thread with the chat send route, and into a running one as a queued follow-up", async () => {
    const sendChatMessage = vi.fn((_id: string, _text: string, _delta: (d: string) => void, _sel?: unknown, _act?: unknown, onDispatched?: () => void) => {
      onDispatched?.();
      return new Promise<never>(() => {});
    });
    const sendFollowUp = vi.fn(async () => {});
    render(<WorldFloor departments={departments} label="World" data={chatData({ sendChatMessage: sendChatMessage as unknown as DesktopData["sendChatMessage"], sendFollowUp })} />);
    fireEvent.click(screen.getByRole("button", { name: /^Write docs/ }));
    const box = await screen.findByRole("textbox", { name: labels.worldChatPlaceholder });
    fireEvent.change(box, { target: { value: "  also the README  " } });
    fireEvent.submit(box.closest("form")!);
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledWith("t2", "also the README", expect.any(Function), undefined, undefined, expect.any(Function), expect.any(String)));
    await waitFor(() => expect((box as HTMLInputElement).value).toBe(""));
    fireEvent.click(screen.getByRole("button", { name: /^Fix sign-in/ }));
    const running = await screen.findByRole("textbox", { name: labels.worldChatPlaceholder });
    fireEvent.change(running, { target: { value: "check the tests" } });
    fireEvent.submit(running.closest("form")!);
    await waitFor(() => expect(sendFollowUp).toHaveBeenCalledWith("t1", "check the tests", { type: "queue_after_active" }, undefined, undefined, expect.any(String)));
  });
  it("offers Stop only while it runs, through the chat's stop route", async () => {
    const stopChatRun = vi.fn(async () => {});
    render(<WorldFloor departments={departments} data={chatData({ stopChatRun })} />);
    fireEvent.click(screen.getByRole("button", { name: /^Fix sign-in/ }));
    fireEvent.click(await screen.findByRole("button", { name: labels.stopRun }));
    expect(stopChatRun).toHaveBeenCalledWith("t1");
    fireEvent.click(screen.getByRole("button", { name: /^Write docs/ }));
    await screen.findByRole("dialog", { name: "Write docs" });
    expect(screen.queryByRole("button", { name: labels.stopRun })).toBeNull();
  });
  it("keeps the text when sending fails and says so", async () => {
    const sendChatMessage = vi.fn(async () => { throw new Error("down"); });
    render(<WorldFloor departments={departments} data={chatData({ sendChatMessage })} />);
    fireEvent.click(screen.getByRole("button", { name: /^Write docs/ }));
    const box = await screen.findByRole<HTMLInputElement>("textbox", { name: labels.worldChatPlaceholder });
    fireEvent.change(box, { target: { value: "hello" } });
    fireEvent.submit(box.closest("form")!);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(box.value).toBe("hello");
  });
  it("reads markdown as one plain line", () => {
    expect(plain("## Title\n- **bold** and [link](https://x.y)\n```js\nx\n```")).toBe("Title bold and link");
  });
});

describe("motion", () => {
  const dept = (status: WorldAgent["status"], extra: WorldAgent[] = []): WorldDepartment[] =>
    [{ id: "app", title: "Arca app", agents: [agent("h1", { status }), agent("h2", { status: "done" }), ...extra] }];
  const hopping = () => [...document.querySelectorAll("button.agent[data-hopping]")].map((n) => n.getAttribute("aria-label")!.split(",")[0]);
  it("hops when its status moves it to a new spot, and not on the floor's first paint", () => {
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    expect(hopping()).toEqual([]);
    rerender(<WorldFloor departments={dept("idle")} />);
    expect(hopping()).toEqual(["Task h1"]);
    expect(document.querySelector<HTMLElement>("button.agent[data-hopping]")!.style.getPropertyValue("--hops")).toMatch(/^[34]$/);
  });
  it("stays put when the status changes but the spot does not", () => {
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    rerender(<WorldFloor departments={dept("approval")} />);
    expect(hopping()).toEqual([]);
  });
  it("sends my Arca to the desk of whoever starts working, then home", () => {
    vi.useFakeTimers();
    const { rerender } = render(<WorldFloor departments={dept("done")} />);
    const arca = () => document.querySelector<HTMLElement>(".captain")!;
    const home = arca().style.transform;
    rerender(<WorldFloor departments={dept("working")} />);
    expect(arca().hasAttribute("data-hopping")).toBe(true);
    expect(arca().style.transform).not.toBe(home);
    act(() => { vi.advanceTimersByTime(5000); });
    expect(arca().style.transform).toBe(home);
  });
  it("under reduced motion nothing hops and no animation frame loop runs", () => {
    reduced(true);
    const frame = vi.spyOn(window, "requestAnimationFrame");
    const { rerender } = render(<WorldFloor departments={dept("working")} />);
    rerender(<WorldFloor departments={dept("idle")} />);
    expect(hopping()).toEqual([]);
    expect(document.querySelector(".captain[data-hopping]")).toBeNull();
    expect(frame).not.toHaveBeenCalled();
  });
  it("the stylesheet animates only where motion is allowed, and pauses with the floor", () => {
    const css = readFileSync("src/styles/world-floor.css", "utf8");
    const allowed = css.indexOf("@media (prefers-reduced-motion: no-preference) {");
    expect(css.slice(0, allowed)).not.toMatch(/animation:/);
    expect(css.slice(allowed)).toContain("office-hop");
    expect(css).toContain(".world-floor[data-paused] *");
  });
});

describe("World", () => {
  const view = (worldAgents: DesktopData["worldAgents"], onOpen = () => {}) => {
    const data = fixtureData({ ...(worldAgents ? { worldAgents } : {}) });
    return render(<World data={data} onOpen={onOpen} />);
  };
  it("is the office alone: the agents in their rooms, nothing else on the page", async () => {
    await act(async () => { view(async () => [{ id: "app", title: "Arca app", agents: [agent("a1", { title: "Fix sign-in" })] }]); });
    expect(await screen.findByRole("button", { name: /^Fix sign-in/ })).toBeTruthy();
    expect(screen.queryByRole("heading")).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(screen.queryByText(labels.worldEmptyHint)).toBeNull();
  });
  it("with no agents my Arca stands at its desk and one line says what to do", async () => {
    await act(async () => { view(async () => []); });
    expect(await screen.findByText(labels.worldEmptyHint)).toBeTruthy();
    expect(document.querySelector(".captain")).toBeTruthy();
    expect(document.querySelectorAll("button.agent")).toHaveLength(0);
  });
  it("a host without the route shows the same empty office", async () => {
    await act(async () => { view(undefined); });
    expect(await screen.findByText(labels.worldEmptyHint)).toBeTruthy();
  });
  it("new copy says Arca, never ARCA", () => {
    for (const key of ["worldChatPlaceholder", "worldChatEmpty", "worldChatFailed", "worldOpenThread", "worldEmptyHint"] as const) {
      expect(catalogs.en[key]).not.toMatch(/ARCA/);
      expect(catalogs.ko[key]).not.toMatch(/ARCA/);
    }
  });
});
