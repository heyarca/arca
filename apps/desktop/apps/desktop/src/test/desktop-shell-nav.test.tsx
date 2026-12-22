import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ChatColorSection } from "../components/ChatColorSection";
import { AppearanceProvider } from "../design/appearance";
import { CHARACTER_STORAGE_KEY, characterTables } from "../design/characterColor";
import { SWATCHES } from "../design/chatColor";
import type { ChatMessage, ChatProvider, ChatSelection, ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, snapshot, startOnAgent } from "./fixtures";
import { findSelectTrigger, selectTrigger, selectValue } from "./select";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const thread = (id: string, title: string, extra: Record<string, unknown> = {}): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...extra }) as ChatThread;
const threads = [
  thread("a", "Release notes", { project: "arca-app", status: "running", model: "gpt-6.2-sol" }),
  thread("b", "Weekend plan"),
  thread("main", "메인 관제"),
];
const row = { id: "m1", createdAt: Date.parse(at), phase: "complete" as const, title: "Design sync", tldr: "Ship the nav.", provider: null, model: null };
const localMeetings = { list: async () => ({ meetings: [row], promises: [] }), detail: async () => { throw new Error("none"); },
  import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false };
const entry = (name: string) => within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name });

beforeEach(startOnAgent);

describe("desktop shell navigation", () => {
  it("shows the Arca lockup in the sidebar without replacing the chat mascot", async () => {
    const { container } = render(<App data={fixtureData()} />);
    expect(screen.getByRole("img", { name: "Arca" }).getAttribute("src")).toContain("Arca-light.svg");
    expect(container.querySelector(`.nav-button[aria-label='${labels.agent}'] img`)?.getAttribute("src")).toContain("arca-character");
    await screen.findByText(labels.emptyChats);
  });

  it("shows exactly Notetaker, Agent and World, in that order", async () => {
    render(<App data={fixtureData()} />);
    expect(within(screen.getByRole("navigation")).getAllByRole("button").map((button) => button.getAttribute("aria-label")))
      .toEqual(["Notetaker", "Agent", "World"]);
    expect(entry(labels.agent).getAttribute("aria-current")).toBe("page");
    await screen.findByText(labels.emptyChats);
  });

  it("opens the main chat from Agent, whichever chat was open last", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    expect(await screen.findByText("Body of 메인 관제")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Weekend plan" }));
    expect(await screen.findByText("Body of Weekend plan")).toBeTruthy();
    fireEvent.click(entry(labels.agent));
    expect(await screen.findByText("Body of 메인 관제")).toBeTruthy();
    // The same from another place, after a side chat.
    fireEvent.click(screen.getByRole("button", { name: "Weekend plan" }));
    await screen.findByText("Body of Weekend plan");
    fireEvent.click(entry(labels.world));
    fireEvent.click(entry(labels.agent));
    expect(await screen.findByText("Body of 메인 관제")).toBeTruthy();
  });

  it("opens the composer that starts the main chat before there is one, and keeps what is typed in it", async () => {
    const send = vi.fn(async () => ({ id: "r", role: "assistant" as const, markdown: "Hi", createdAt: at }));
    render(<App data={fixtureData({ listChatThreads: async () => [thread("b", "Weekend plan")], sendChatMessage: send })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Weekend plan" }));
    await screen.findByText("Body of Weekend plan");
    fireEvent.click(entry(labels.agent));
    await waitFor(() => expect(screen.queryByText("Body of Weekend plan")).toBeNull());
    fireEvent.input(await screen.findByRole("textbox", { name: labels.talkToArca }), { target: { value: "Plan my week" } });
    fireEvent.click(entry(labels.agent));
    expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca }).value).toBe("Plan my week");
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await waitFor(() => expect(send).toHaveBeenCalled());
    expect(JSON.parse(localStorage.getItem("arcaSidebarPrefs")!).mainThread).toBe("fixture-thread");
  });

  it("marks Agent while the main chat has something new, until it is on view", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    const id = "a".repeat(64);
    let seen = "2026-11-30T09:00:00Z";
    const main = () => thread(id, "메인 관제", { lastVisitedAt: seen, latestRun: { status: "completed", completedAt: "2026-11-30T09:05:00Z" } });
    const visit = vi.fn(async () => { seen = "2026-11-30T09:06:00Z"; });
    localStorage.clear();
    render(<App data={fixtureData({ localMeetings, listChatThreads: async () => [thread("b", "Weekend plan"), main()], readChatThread: async () => main(), manageChatThread: visit })} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.agentUnread }));
    expect(await screen.findByText("Body of 메인 관제")).toBeTruthy();
    expect(visit).toHaveBeenCalledWith(id, { action: "visit", opened: true });
    fireEvent.click(entry(labels.world));
    await waitFor(() => expect(entry(labels.agent)).toBeTruthy());
    expect(screen.queryByRole("button", { name: labels.agentUnread })).toBeNull();
  });

  it("uses /agent-sessions to add a previous answer to the current draft without sending", async () => {
    HTMLDialogElement.prototype.showModal ??= function () { this.open = true; };
    HTMLDialogElement.prototype.close ??= function () { this.open = false; };
    const send = vi.fn();
    const session = thread("p", "Review");
    render(<App data={fixtureData({
      listChatThreads: async () => [session], readChatThread: async () => session, sendChatMessage: send,
      agentSessions: {
        status: async () => ({ version: "1", sources: ["arca"], available: ["arca"] }),
        configure: vi.fn(),
        search: async () => [{ source: "arca", title: "Last week", excerpt: "Postpone the rollout", date: "" }],
      },
    })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Review" }));
    await screen.findByRole("article");
    const composer = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    const input = composer();
    input.value = "Follow up /agent-sessions";
    input.setSelectionRange(input.value.length, input.value.length);
    fireEvent.input(input);
    fireEvent.click(await screen.findByRole("option", { name: /\/agent-sessions/ }));
    fireEvent.change(await screen.findByRole("searchbox"), { target: { value: "rollout" } });
    fireEvent.click(screen.getByRole("button", { name: labels.agentSessionsSearch }));
    fireEvent.click(await screen.findByRole("button", { name: labels.agentSessionsInsert }));
    await waitFor(() => expect(composer().value).toContain("Postpone the rollout"));
    expect(composer().value).toContain("Follow up");
    expect(composer().value).not.toContain("/agent-sessions");
    expect(send).not.toHaveBeenCalled();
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
    // Settings opens over the chat on Agent Skills, with the chat's project chosen.
    expect((await screen.findByRole("tab", { name: labels.agentSkills })).getAttribute("aria-selected")).toBe("true");
    await waitFor(() => expect(preview).toHaveBeenCalledWith(project.id));
    expect(screen.getByRole("article")).toBeTruthy();
    expect(send).not.toHaveBeenCalled();
    expect(link).not.toHaveBeenCalled();
  });

  it("forgets the /agent-skills project when Settings is opened another way", async () => {
    const preview = vi.fn(async () => ({ skills: [] }));
    const project = { id: "app", title: "Arca project", workspaceRoot: "/fixture/arca" };
    const session = thread("p", "Review", { projectId: project.id });
    render(<App data={fixtureData({
      listProjects: async () => [project],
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
    await waitFor(() => expect(preview).toHaveBeenCalledWith(project.id));
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    preview.mockClear();

    fireEvent.keyDown(window, { key: ",", metaKey: true });
    fireEvent.click(await screen.findByRole("tab", { name: labels.agentSkills }));
    expect(selectValue(await findSelectTrigger(labels.agentSkillsProject))).toBe("");
    expect(preview).not.toHaveBeenCalled();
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
    await screen.findByRole("heading", { name: labels.agentSkills });
    expect(preview).not.toHaveBeenCalled();
    await act(async () => listed([project]));
    await waitFor(() => expect(preview).toHaveBeenCalledWith(project.id));
    expect(selectValue(selectTrigger(labels.agentSkillsProject))).toBe(project.id);
  });

  it("opens Agent Skills from Scratch with no project chosen", async () => {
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
    await screen.findByRole("heading", { name: labels.agentSkills });
    expect(await screen.findByText(labels.agentSkillsNoProjects)).toBeTruthy();
    expect(preview).not.toHaveBeenCalled();
    expect(send).not.toHaveBeenCalled();
  });

  it("pins the main control thread first, reads optional engine fields, and jumps with ⌘1…⌘9", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    const list = within(await screen.findByRole("region", { name: labels.recentChats }));
    const rows = await list.findAllByRole("button", { name: /Release notes|Weekend plan|메인 관제/ });
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["메인 관제", "Release notes", "Weekend plan"]);
    expect(rows[0]!.textContent).toContain(labels.mainChat);
    expect(rows[1]!.textContent).toContain("arca-app");
    expect(rows[1]!.getAttribute("data-running")).toBe("true");
    expect(rows[2]!.closest("section")?.getAttribute("aria-label")).toBe(labels.threads);
    expect(rows[2]!.textContent).toContain(labels.noProject);
    expect(rows[2]!.textContent).not.toContain(labels.product);
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of Release notes")).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of 메인 관제")).toBeTruthy();
    // ⌘N goes back to a new chat.
    fireEvent.keyDown(window, { key: "n", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("article")).toBeNull());
  });

  it("folds the quest panel away and back", async () => {
    render(<App data={fixtureData()} />);
    const panel = within(await screen.findByRole("region", { name: labels.quests }));
    fireEvent.click(panel.getByRole("button", { name: labels.questHide }));
    fireEvent.click(screen.getByRole("button", { name: labels.questShow }));
    expect(screen.getByRole("button", { name: labels.questHide })).toBeTruthy();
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

  it("counts a reply that arrived in the background as read once the person comes back to it", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    const id = "a".repeat(64);
    let seen = "2026-11-30T09:00:00Z";
    const main = () => thread(id, "메인 관제", { lastVisitedAt: seen, latestRun: { status: "completed", completedAt: "2026-11-30T09:05:00Z" } });
    const visit = vi.fn(async (_id: string, action: { opened?: boolean }) => { if (!action.opened) seen = "2026-11-30T09:06:00Z"; });
    render(<App data={fixtureData({ localMeetings, listChatThreads: async () => [main()], readChatThread: async () => main(), manageChatThread: visit as never })} />);
    await screen.findByText("Body of 메인 관제");
    expect(visit).not.toHaveBeenCalledWith(id, { action: "visit", opened: false });
    focus.mockReturnValue(true);
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(visit).toHaveBeenCalledWith(id, { action: "visit", opened: false });
    fireEvent.click(entry(labels.world));
    expect(entry(labels.agent)).toBeTruthy();
  });

  it("shows the local Brain on the Wiki side", async () => {
    render(<App data={fixtureData({
      memoryIndex: async () => ({ ownerId: "me", entries: [{ id: "p", kind: "project", name: "Arca desktop", lastAt: 1, role: null, org: null }], promises: [], decisions: [], memoryCount: 3 }),
      memoryEntity: async () => ({ entity: { id: "p", kind: "project", name: "Arca desktop" }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
      memorySearch: async () => ({ claims: [] }),
    })} />);
    fireEvent.click(entry(labels.notetaker));
    fireEvent.click(await screen.findByRole("button", { name: labels.libraryUiWiki }));
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryProjects }));
    fireEvent.click(await screen.findByRole("button", { name: "Arca desktop" }));
    expect(await within(screen.getByRole("article")).findByRole("heading", { name: "Arca desktop" })).toBeTruthy();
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

  it("opens the Notetaker on Recordings, with the Wiki one click away in the same place", async () => {
    render(<App data={fixtureData({ localMeetings })} />);
    fireEvent.click(entry(labels.notetaker));
    const recordings = await screen.findByRole("button", { name: labels.recordings });
    expect(recordings.getAttribute("aria-current")).toBe("true");
    expect(screen.getByRole("heading", { name: labels.notetaker, level: 1 })).toBeTruthy();
    expect(await screen.findByText("Design sync")).toBeTruthy();
    expect(screen.queryByRole("tablist", { name: labels.memorySegments })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: labels.libraryUiWiki }));
    expect(await screen.findByRole("tablist", { name: labels.memorySegments })).toBeTruthy();
    const recent = within(await screen.findByRole("region", { name: labels.memoryRecentRecordings }));
    expect(await recent.findByRole("button", { name: /Design sync/ })).toBeTruthy();
    expect(entry(labels.notetaker).getAttribute("aria-current")).toBe("page");
    // The sidebar entry comes back to the recordings.
    fireEvent.click(entry(labels.notetaker));
    expect((await screen.findByRole("button", { name: labels.recordings })).getAttribute("aria-current")).toBe("true");
    expect(screen.queryByRole("tablist", { name: labels.memorySegments })).toBeNull();
  });

  it("keeps the open recording when Notetaker is chosen again", async () => {
    const detail = vi.fn(async () => { throw new Error("none"); });
    render(<App data={fixtureData({ localMeetings: { ...localMeetings, detail } })} />);
    fireEvent.click(entry(labels.notetaker));
    fireEvent.click(await screen.findByRole("button", { name: /Design sync/ }));
    await waitFor(() => expect(detail).toHaveBeenCalledWith("m1"));
    const open = () => document.querySelector(".swiftLib-list [aria-current='true']")?.textContent;
    const before = document.querySelector(".swiftLib-detail");
    fireEvent.click(entry(labels.notetaker));
    expect(document.querySelector(".swiftLib-detail")).toBe(before);
    expect(open()).toBeTruthy();
  });

  it("stays on the Wiki side when a sign-in resolves", async () => {
    let current = snapshot();
    let publish!: (state: typeof current) => void;
    render(<App data={fixtureData({ localMeetings, signInState: async () => current, subscribeSignIn: async (listener) => { publish = listener; return () => {}; } })} />);
    fireEvent.click(entry(labels.notetaker));
    fireEvent.click(await screen.findByRole("button", { name: labels.libraryUiWiki }));
    await screen.findByRole("tablist", { name: labels.memorySegments });
    current = snapshot({ status: "linked", identity }, { revision: 1 });
    await act(async () => publish(current));
    await waitFor(() => expect(screen.getByRole("button", { name: labels.account }).textContent).toContain(identity.email));
    expect((await screen.findByRole("button", { name: labels.libraryUiWiki })).getAttribute("aria-current")).toBe("true");
  });

  it("opens World as the office", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(entry(labels.world));
    expect(await screen.findByRole("group", { name: labels.world })).toBeTruthy();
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
