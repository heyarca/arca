import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Insights } from "../screens/Insights";
import { World } from "../screens/World";
import { useChat } from "../data/useChat";
import { App } from "../App";
import { ChatColorSection } from "../components/ChatColorSection";
import { AppearanceProvider } from "../design/appearance";
import { CHARACTER_STORAGE_KEY, characterTables } from "../design/characterColor";
import { SWATCHES } from "../design/chatColor";
import type { ChatMessage, ChatProvider, ChatSelection, ChatThread } from "../data/contract";
import type { HarnessData, RunSummary } from "../data/harness";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, snapshot } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const thread = (id: string, title: string, extra: Record<string, unknown> = {}): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...extra }) as ChatThread;
const threads = [
  thread("a", "Release notes", { project: "arca-app", status: "running", model: "gpt-6.2-sol" }),
  thread("b", "Weekend plan"),
  thread("main", "메인 관제"),
];

describe("desktop shell navigation", () => {
  it("shows exactly Chat, Memory, Insights, Connect, World and no Library, Day, Condition, Actions or Profile", async () => {
    render(<App data={fixtureData()} />);
    const nav = within(screen.getByRole("navigation"));
    expect(nav.getAllByRole("button").map((button) => button.getAttribute("aria-label")))
      .toEqual([labels.chat, labels.memory, labels.insights, labels.connect, labels.world]);
    expect(screen.queryByText(labels.onThisMac)).toBeNull();
    for (const gone of [labels.library, labels.day, labels.condition, labels.actions, labels.profile]) expect(nav.queryByRole("button", { name: gone })).toBeNull();
    await screen.findByText(labels.emptyChats);
  });

  it("opens project skill links from /agent-skills without sending a chat message", async () => {
    const preview = vi.fn(async () => ({ skills: [] }));
    const link = vi.fn(preview);
    const send = vi.fn();
    const project = { id: "app", title: "Arca project", workspaceRoot: "/fixture/arca" };
    const session = thread("p", "Review", { projectId: project.id });
    render(<App data={fixtureData({
      listProjects: async () => [project],
      listChatThreads: async () => [session],
      readChatThread: async () => session,
      sendChatMessage: send,
      agentSkillLinks: { preview, link },
    })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Review" }));
    await screen.findByRole("article");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    input.value = "/agent-skills";
    input.setSelectionRange(input.value.length, input.value.length);
    fireEvent.input(input);
    fireEvent.click(await screen.findByRole("option", { name: /\/agent-skills/ }));
    await waitFor(() => expect(preview).toHaveBeenCalledWith(project.id));
    expect(send).not.toHaveBeenCalled();
    expect(link).not.toHaveBeenCalled();
  });

  it("keeps the chat's project for /agent-skills while the project list is still loading", async () => {
    const preview = vi.fn(async () => ({ skills: [] }));
    const project = { id: "app", title: "Arca project", workspaceRoot: "/fixture/arca" };
    const session = thread("p", "Review", { projectId: project.id });
    let listed!: (projects: typeof project[]) => void;
    render(<App data={fixtureData({
      listProjects: () => new Promise((resolve) => { listed = resolve; }),
      listChatThreads: async () => [session],
      readChatThread: async () => session,
      agentSkillLinks: { preview, link: vi.fn() },
    })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Review" }));
    await screen.findByRole("article");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    input.value = "/agent-skills";
    input.setSelectionRange(input.value.length, input.value.length);
    fireEvent.input(input);
    fireEvent.click(await screen.findByRole("option", { name: /\/agent-skills/ }));
    await screen.findByRole("heading", { name: labels.worldAgentSkills });
    expect(preview).not.toHaveBeenCalled();
    await act(async () => listed([project]));
    await waitFor(() => expect(preview).toHaveBeenCalledWith(project.id));
    expect(screen.getByRole<HTMLSelectElement>("combobox", { name: labels.worldAgentSkillsProject }).value).toBe(project.id);
  });

  it("opens and focuses Agent Skills from Scratch without waiting for a project", async () => {
    const preview = vi.fn();
    const send = vi.fn();
    const scratch = thread("scratch-thread", "Scratch notes", { projectId: "unlisted-project" });
    render(<App data={fixtureData({
      listProjects: async () => [],
      listChatThreads: async () => [scratch],
      readChatThread: async () => scratch,
      sendChatMessage: send,
      agentSkillLinks: { preview, link: vi.fn() },
    })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Scratch notes" }));
    await screen.findByRole("article");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    input.value = "/agent-skills";
    input.setSelectionRange(input.value.length, input.value.length);
    fireEvent.input(input);
    fireEvent.click(await screen.findByRole("option", { name: /\/agent-skills/ }));
    const heading = await screen.findByRole("heading", { name: labels.worldAgentSkills });
    await waitFor(() => expect(document.activeElement).toBe(heading));
    expect(screen.getByText(labels.worldAgentSkillsNoProjects)).toBeTruthy();
    expect(preview).not.toHaveBeenCalled();
    expect(send).not.toHaveBeenCalled();
  });

  it("pins the main control thread first, reads optional engine fields, and jumps with ⌘1…⌘9", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    const list = within(await screen.findByRole("region", { name: labels.recentChats }));
    const rows = await list.findAllByRole("button", { name: /Release notes|Weekend plan|메인 관제/ });
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["메인 관제", "Release notes", "Weekend plan"]);
    expect(rows[0]!.textContent).toContain(labels.pinnedThread);
    expect(rows[1]!.textContent).toContain("arca-app");
    expect(rows[1]!.getAttribute("data-running")).toBe("true");
    expect(rows[2]!.textContent).toContain(labels.product);
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of Release notes")).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of 메인 관제")).toBeTruthy();
    // ⌘N goes back to a new chat.
    fireEvent.keyDown(window, { key: "n", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("article")).toBeNull());
  });

  it("puts today's tasks and running workers in the quest panel from the run list", async () => {
    const run = (runId: string, state: RunSummary["state"]): RunSummary => ({ runId, projectId: "p", threadId: null, state, lastEventSequence: 1, createdAt: at, updatedAt: at });
    const harness = { listRuns: async () => [
      { run: run("r1", "awaitingApproval"), title: "Approve the push" },
      { run: run("r2", "running"), title: "Port the colors" },
      { run: run("r3", "succeeded"), title: "Old work" },
    ] } as unknown as HarnessData;
    render(<App data={fixtureData()} harness={harness} />);
    const panel = within(screen.getByRole("region", { name: labels.quests }));
    expect(await panel.findByText("Approve the push")).toBeTruthy();
    expect(panel.getByText("Port the colors")).toBeTruthy();
    expect(panel.queryByText("Old work")).toBeNull();
    expect(panel.queryByRole("heading", { name: labels.questUsage })).toBeNull();
    fireEvent.click(panel.getByRole("button", { name: labels.questHide }));
    expect(screen.getByRole("button", { name: labels.questShow })).toBeTruthy();
  });

  it("opens account, profile and settings in one sheet from the account row and ⌘,", async () => {
    render(<App data={fixtureData({ signInState: async () => snapshot({ status: "linked", identity }) })} />);
    await screen.findByText(labels.emptyChats);
    fireEvent.click(screen.getByRole("button", { name: labels.account }));
    const sheet = within(await screen.findByRole("dialog", { name: labels.account }));
    expect(await sheet.findByText(identity.email)).toBeTruthy();
    fireEvent.click(sheet.getByRole("button", { name: labels.closeSheet }));
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.keyDown(window, { key: ",", metaKey: true });
    expect(within(await screen.findByRole("dialog", { name: labels.account })).getByRole("heading", { name: labels.settings, level: 1 })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("opens Memory on the local Brain and Insights from the stored insight memories", async () => {
    render(<App data={fixtureData({
      memoryGraph: async () => ({ nodes: [
        { id: "d", label: "Mina reviews the draft by Friday", kind: "insight", createdAt: at, source: "meeting", text: "" },
      ], edges: [] }),
      memoryIndex: async () => ({ ownerId: "me", entries: [{ id: "p", kind: "project", name: "Arca desktop", lastAt: 1, role: null, org: null }], promises: [], decisions: [], memoryCount: 3 }),
      memoryEntity: async () => ({ entity: { id: "p", kind: "project", name: "Arca desktop" }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
      memorySearch: async () => ({ claims: [] }),
    })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }));
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryProjects }));
    fireEvent.click(await screen.findByRole("button", { name: "Arca desktop" }));
    expect(await within(screen.getByRole("article")).findByRole("heading", { name: "Arca desktop" })).toBeTruthy();
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.insights }));
    // The insight memory is what Insights lists; the counts are the real store sizes.
    const connections = within(await screen.findByRole("region", { name: labels.insightsConnections }));
    expect(connections.getByText("Mina reviews the draft by Friday")).toBeTruthy();
    // The Memories counter reads the local Brain, not the legacy graph.
    await waitFor(() => expect(screen.getByText(labels.insightsStatMemories).nextElementSibling?.textContent).toBe("3"));
    expect(document.querySelector(".insights button")).toBeNull();
  });

  it("only shows an empty quest list after a successful retry", async () => {
    const listRuns = vi.fn().mockRejectedValueOnce(new Error("engine starting")).mockResolvedValue([]);
    const harness = { listRuns } as unknown as HarnessData;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    render(<App data={fixtureData({
      memoryIndex: async () => ({ ownerId: "me", entries: [], decisions: [], promises: [], memoryCount: 1 }),
      memoryEntity: async () => { throw new Error("unused"); },
    })} harness={harness} />);
    const panel = within(screen.getByRole("region", { name: labels.quests }));
    const retry = await panel.findByRole("button", { name: labels.tryAgain });
    expect(panel.queryByText(labels.questTodayEmpty)).toBeNull();
    expect(panel.queryByText(labels.questWorkersEmpty)).toBeNull();
    fireEvent.click(retry);
    expect(await panel.findByText(labels.questTodayEmpty)).toBeTruthy();
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });

  const ai = (driver: string, state: ChatProvider["state"], available = state === "ready"): ChatProvider => ({
    id: driver, driver, name: driver, available, state, authStatus: available ? "authenticated" : state === "signIn" ? "unauthenticated" : "unknown",
    models: [{ id: `${driver}-m`, name: `${driver} model`, reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], defaultMode: "full-access",
  });

  it("goes straight to the chat with suggestions when this Mac is already signed in, with no setup step", async () => {
    const sent = vi.fn<(id: string, text: string, onDelta: (d: string) => void, selection?: ChatSelection) => Promise<ChatMessage>>(async (_id, text, onDelta) => { onDelta("Here is a plan."); return { id: "r", role: "assistant", markdown: text, createdAt: at }; });
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "ready"), ai("claudeAgent", "signIn")], sendChatMessage: sent })} />);
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    await waitFor(() => expect(chip.disabled).toBe(false));
    fireEvent.click(chip);
    await waitFor(() => expect(sent).toHaveBeenCalled());
    expect(sent.mock.calls[0]![1]).toBe(labels.firstChipPlanPrompt);
    expect(sent.mock.calls[0]![3]).toMatchObject({ provider: "codex", accessMode: "full-access" });
    expect(screen.queryByRole("region", { name: labels.firstRunTitle })).toBeNull();
    expect(document.querySelector("dialog")).toBeNull();
  });

  it("on a Mac with nothing signed in, connects ChatGPT from the chat and returns to it by itself", async () => {
    let codex = ai("codex", "signIn");
    const loginInTerminal = vi.fn(async () => {});
    const focusApp = vi.fn(async () => {});
    const providerAction = vi.fn(async () => null);
    const sendChatMessage = vi.fn(async () => ({ id: "r", role: "assistant" as const, markdown: "Hi", createdAt: at }));
    render(<App data={fixtureData({ providerAction, loginInTerminal, focusApp, sendChatMessage, listChatProviders: async () => [codex, ai("claudeAgent", "signIn")] })} />);
    const panel = async () => within(await screen.findByRole("region", { name: labels.firstRunTitle }));
    expect((await panel()).getByRole("button", { name: labels.firstRunConnectClaude })).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.firstChipPlan })).toBeNull();
    // A first message typed now waits for the connection instead of failing.
    const composer = screen.getByRole("textbox", { name: labels.talkToArca });
    fireEvent.change(composer, { target: { value: "hello" } });
    fireEvent.keyDown(composer, { key: "Enter" });
    expect(await within(screen.getByRole("group", { name: labels.queuedTitle })).findByText("hello")).toBeTruthy();
    fireEvent.click((await panel()).getByRole("button", { name: labels.firstRunConnectChatGPT }));
    await waitFor(() => expect(loginInTerminal).toHaveBeenCalledWith("codex"));
    expect(await (await panel()).findByText(labels.firstRunWaiting.replace("{name}", labels.firstRunChatGPT))).toBeTruthy();
    codex = ai("codex", "ready");
    await act(async () => window.dispatchEvent(new Event("focus")));
    await waitFor(() => expect(screen.queryByRole("region", { name: labels.firstRunTitle })).toBeNull());
    expect(focusApp).toHaveBeenCalled();
    // The waiting message went out on the new provider.
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledWith("fixture-thread", "hello", expect.any(Function),
      expect.objectContaining({ provider: "codex" }), expect.any(Function), expect.any(Function), expect.any(String), undefined, expect.any(Function)));
  });

  it("says it is checking while the engine probes, and offers nothing to click yet", async () => {
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "checking")] })} />);
    expect(await screen.findByText(labels.firstRunChecking)).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.firstRunConnectChatGPT })).toBeNull();
  });

  it("puts recent recordings on Memory and opens Library from See all", async () => {
    const row = { id: "m1", createdAt: Date.parse(at), phase: "complete" as const, title: "Design sync", tldr: "Ship the nav.", provider: null, model: null };
    const localMeetings = { list: async () => ({ meetings: [row], promises: [] }), detail: async () => { throw new Error("none"); },
      import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false };
    render(<App data={fixtureData({ localMeetings })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }));
    const recent = within(await screen.findByRole("region", { name: labels.memoryRecentRecordings }));
    expect(await recent.findByText("Design sync")).toBeTruthy();
    fireEvent.click(recent.getByRole("button", { name: labels.memorySeeAll }));
    expect(await screen.findByPlaceholderText(labels.libraryUiSearchLibrary)).toBeTruthy();
    expect(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }).getAttribute("aria-current")).toBe("page");
  });

  it("lists brain people in Connect and forwards a chat as text", async () => {
    const copied: string[] = [];
    render(<App data={fixtureData({
      listChatThreads: async () => threads,
      brainPeople: async () => [{ id: "p1", name: "Yeo Joonho", openPromises: 2 }],
      copyMarkdownCode: async (text) => { copied.push(text); },
    })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.connect }));
    const people = within(await screen.findByRole("region", { name: labels.connectPeople }));
    expect(await people.findByText("Yeo Joonho")).toBeTruthy();
    expect(people.getByText(labels.connectOpenPromises.replace("{count}", "2"))).toBeTruthy();
    const forward = within(screen.getByRole("region", { name: labels.connectForward }));
    fireEvent.click(await forward.findByRole("button", { name: `${labels.connectForwardAction}: Release notes` }));
    fireEvent.click(await screen.findByRole("button", { name: labels.connectCopy }));
    expect(await screen.findByText(labels.connectCopied)).toBeTruthy();
    expect(copied[0]).toContain("# Release notes");
    expect(copied[0]).toContain("Body of Release notes");
    // No Arca-to-Arca send exists, so there is no Send button; the share menu shows only when the shell has one.
    expect(screen.queryByRole("button", { name: labels.connectShareMac })).toBeNull();
  });

  it("keeps forward actions disabled until retry can read the full message", async () => {
    const detail = vi.fn().mockRejectedValueOnce(new Error("unavailable")).mockResolvedValue(threads[0]);
    const copy = vi.fn();
    render(<App data={fixtureData({ listChatThreads: async () => [{ ...threads[0]!, messages: [] }],
      readChatThread: detail, copyMarkdownCode: copy, shareText: async () => {} })} />);
    fireEvent.click(screen.getByRole("button", { name: labels.connect }));
    fireEvent.click(await screen.findByRole("button", { name: labels.connectForwardAction + ": Release notes" }));
    const dialog = within(await screen.findByRole("dialog", { name: labels.connectForward }));
    const retry = await dialog.findByRole("button", { name: labels.tryAgain });
    const copyButton = dialog.getByRole<HTMLButtonElement>("button", { name: labels.connectCopy });
    expect(copyButton.disabled).toBe(true);
    expect(dialog.getByRole<HTMLButtonElement>("button", { name: labels.connectShareMac }).disabled).toBe(true);
    fireEvent.click(copyButton);
    expect(copy).not.toHaveBeenCalled();
    fireEvent.click(retry);
    await waitFor(() => expect(copyButton.disabled).toBe(false));
    fireEvent.click(copyButton);
    expect(copy).toHaveBeenCalledWith(expect.stringContaining("Body of Release notes"));
  });

  it("rolls all weekly metrics over at local Monday midnight and counts every run state", async () => {
    vi.useFakeTimers();
    const sunday = new Date(2026, 10, 29, 23, 59, 59);
    vi.setSystemTime(sunday);
    const row = { id: "meeting", title: "Design", tldr: null, createdAt: sunday.getTime(), phase: "complete" as const, provider: null, model: null };
    const data = fixtureData({ listChatThreads: async () => [thread("sun", "Sunday", { updatedAt: sunday.toISOString() })],
      localMeetings: { list: async () => ({ meetings: [row], promises: [] }), detail: async () => { throw new Error(); },
        import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false } });
    const states: RunSummary["state"][] = ["accepted", "queued", "running", "awaitingApproval", "needsReconciliation", "failed", "stopped", "succeeded"];
    const harness = { listRuns: async () => states.map(state => ({ run: { state } })) } as unknown as HarnessData;
    function View() { return <Insights data={data} chat={useChat(data)} harness={harness} />; }
    await act(async () => { render(<View />); });
    const count = (label: string) => screen.getByText(label).nextElementSibling?.textContent;
    expect(count(labels.insightsStatChatsWeek)).toBe("1");
    expect(count(labels.insightsStatRecordingsWeek)).toBe("1");
    expect(screen.getByRole("region", { name: labels.insightsWhereWorked })).toBeTruthy();
    const progress = screen.getByRole("progressbar", { name: labels.insightsTasksDone });
    expect([progress.getAttribute("aria-valuenow"), progress.getAttribute("aria-valuemax")]).toEqual(["1", "8"]);
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(count(labels.insightsStatChatsWeek)).toBe("0");
    expect(count(labels.insightsStatRecordingsWeek)).toBe("0");
    expect(screen.queryByRole("region", { name: labels.insightsWhereWorked })).toBeNull();
  });

  it("counts the 30 local dates ending today and expires old activity at midnight", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 10, 30, 23, 59, 59));
    const data = fixtureData({ chatActivityDays: async () => ["2026-10-31", "2026-11-01", "2026-11-10", "2026-11-28", "2026-11-29"],
      listChatThreads: async () => [thread("metadata", "Renamed", { updatedAt: new Date().toISOString(), messages: [] })] });
    function View() { return <World data={data} chat={useChat(data)} onTry={() => {}} />; }
    await act(async () => { render(<View />); });
    expect(screen.getByText(labels.worldStreakDays.replace("{count}", "2"))).toBeTruthy();
    expect(screen.getByText(labels.worldStreakDetail.replace("{count}", "4"))).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(screen.getByText(labels.worldStreakDays.replace("{count}", "0"))).toBeTruthy();
    expect(screen.getByText(labels.worldStreakDetail.replace("{count}", "3"))).toBeTruthy();
  });

  it("shows Insights from real sources and World's skills with Try it filling the composer", async () => {
    render(<App data={fixtureData({
      listChatThreads: async () => threads.map((thread) => ({ ...thread, updatedAt: new Date().toISOString(),
        messages: thread.messages.map(m => ({ ...m, createdAt: new Date().toISOString() })) })),
      brainPeople: async () => [{ id: "p1", name: "Yeo Joonho", openPromises: 0 }],
      promiseCounts: async () => ({ open: 1, done: 3, broken: 7, snoozed: 0 }),
      skillCatalog: async () => [{ id: "web", nameKo: "웹 검색", nameEn: "Web search", blurbKo: "", blurbEn: "Searches the web.",
        requirement: { kind: "anthropic" }, tryPromptKo: "오늘 환율", tryPromptEn: "Check today's USD/KRW rate" }],
    })} />);
    await screen.findByText(labels.pinnedThread);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.insights }));
    expect((await screen.findByText(labels.insightsStatChatsWeek)).nextElementSibling?.textContent).toBe("3");
    expect(within(await screen.findByRole("region", { name: labels.insightsWhoMet })).getByText("Yeo Joonho")).toBeTruthy();
    expect(within(await screen.findByRole("region", { name: labels.insightsProgress })).getByRole("progressbar", { name: labels.insightsPromisesKept }).getAttribute("aria-valuenow")).toBe("3");
    expect(screen.getByRole("progressbar", { name: labels.insightsPromisesKept }).getAttribute("aria-valuemax")).toBe("11");
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.world }));
    expect(await screen.findByText(labels.worldStreakDays.replace("{count}", "1"))).toBeTruthy();
    const skills = within(await screen.findByRole("region", { name: labels.worldSkills }));
    expect(await skills.findByText("Web search")).toBeTruthy();
    fireEvent.click(skills.getByRole("button", { name: labels.worldTry }));
    const composer = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    expect(composer.value).toBe("Check today's USD/KRW rate");
    fireEvent.input(composer, { target: { value: "" } });
    const nav = within(screen.getByRole("navigation", { name: labels.primaryNavigation }));
    fireEvent.click(nav.getByRole("button", { name: labels.memory }));
    await screen.findByRole("heading", { name: labels.memory });
    fireEvent.click(nav.getByRole("button", { name: labels.chat }));
    expect((await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca })).value).toBe("");
  });
});

describe("the Arca character", () => {
  it("draws the current character everywhere and never the old PetBody art", async () => {
    render(<App data={fixtureData()} />);
    await screen.findByText(labels.emptyChats);
    const sources = Array.from(document.querySelectorAll<HTMLImageElement>(".arca-pet img")).map((img) => img.getAttribute("src") ?? "");
    expect(sources.length).toBeGreaterThan(0);
    expect(sources.every((src) => src.includes("arca-character"))).toBe(true);
    expect(document.querySelector("img[src*='PetBody'], .arca-pet-eye")).toBeNull();
  });

  it("opens the color editor from the hero character with Enter, and closes it with Esc", async () => {
    render(<App data={fixtureData()} />);
    const hero = await screen.findByRole("button", { name: labels.characterEditorOpen });
    expect(hero.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(hero);
    const editor = within(await screen.findByRole("dialog", { name: labels.characterEditor }));
    expect(editor.getByRole("radiogroup", { name: labels.chatColor })).toBeTruthy();
    expect(editor.getByRole("radiogroup", { name: labels.characterColor })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(hero);
  });

  it("picks a character color independently of the chat color and keeps it across a remount", () => {
    const tree = () => <LanguageProvider><AppearanceProvider><ChatColorSection /></AppearanceProvider></LanguageProvider>;
    const first = render(tree());
    const characterRow = within(screen.getByRole("radiogroup", { name: labels.characterColor }));
    fireEvent.click(characterRow.getByRole("radio", { name: "Blue" }));
    expect(localStorage.getItem(CHARACTER_STORAGE_KEY)).toBe("blue");
    expect(document.documentElement.dataset.chatColor).toBeUndefined();
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
    first.unmount();
    render(tree());
    expect((within(screen.getByRole("radiogroup", { name: labels.characterColor })).getByRole("radio", { name: "Blue" }) as HTMLInputElement).checked).toBe(true);
    expect((within(screen.getByRole("radiogroup", { name: labels.chatColor })).getByRole("radio", { name: "Arca" }) as HTMLInputElement).checked).toBe(true);
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
  });

  it("recolors every swatch with a full gradient map that keeps the face layer white", () => {
    for (const swatch of SWATCHES) {
      const { r, g, b } = characterTables(swatch.hex);
      for (const table of [r, g, b]) {
        const values = table.split(" ").map(Number);
        expect(values, swatch.id).toHaveLength(16);
        expect(values.every((value) => value >= 0 && value <= 1), swatch.id).toBe(true);
      }
      // Shading survives: the map runs dark to light for every swatch, black and cream included.
      const luma = (i: number) => .2126 * Number(r.split(" ")[i]) + .7152 * Number(g.split(" ")[i]) + .0722 * Number(b.split(" ")[i]);
      expect(luma(15) - luma(0), swatch.id).toBeGreaterThan(.3);
    }
  });
});
