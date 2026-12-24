import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { modelLabel } from "../components/ModelPicker";
import type { ChatProvider, ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, startOnAgent } from "./fixtures";
import { newChatInProject } from "./sidebar";

const labels = catalogs.en;
async function openTerminalFromMenu() {
  fireEvent.click(await screen.findByRole("button", { name: labels.attachMenu }));
  fireEvent.click(within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole("menuitemcheckbox", { name: /terminal/i }));
}
const at = "2026-11-30T09:00:00Z";
const threads: ChatThread[] = [
  { id: "one", title: "First", createdAt: at, updatedAt: at, messages: [{ id: "m1", role: "assistant", markdown: "Keep the release notes short", createdAt: at }] },
  { id: "two", title: "Second", createdAt: at, updatedAt: at, messages: [{ id: "m2", role: "assistant", markdown: "Second body", createdAt: at }] },
];
const providers = [
  { id: "claude", name: "Claude", available: true, authStatus: "authenticated", accessModes: ["approval-required"], models: [
    { id: "fable-5.2", name: "Fable 5.2", reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium", isDefault: true }, { id: "high", name: "High" }, { id: "max", name: "Max" }], speedTiers: [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }] },
    { id: "opus-5.5", name: "Opus 5.5", reasoningLevels: [{ id: "high", name: "High", isDefault: true }], speedTiers: [] }] },
  { id: "codex", name: "Codex", available: true, authStatus: "authenticated", accessModes: ["approval-required"], models: [{ id: "gpt-6.2-sol", name: "GPT-6.2 Sol", reasoningLevels: [], speedTiers: [] }] },
  { id: "gemini", name: "Gemini", available: true, authStatus: "unauthenticated", accessModes: [], models: [{ id: "g", name: "Gemini", reasoningLevels: [], speedTiers: [] }] },
] satisfies ChatProvider[];
const withProviders = (extra: Partial<DesktopData> = {}) => ({ ...fixtureData({ listChatThreads: async () => threads, ...extra }), listChatProviders: async () => providers }) as DesktopData;

function selectText(text: string) {
  const host = [...document.querySelectorAll("[data-message-id]")].find((element) => element.textContent?.includes(text))!;
  const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  let node = walker.nextNode();
  while (node && !node.textContent?.includes(text)) node = walker.nextNode();
  if (!node) throw new Error(`no text node for ${text}`);
  const range = document.createRange();
  range.setStart(node, 5);
  range.setEnd(node, 12);
  const selection = document.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  fireEvent.mouseUp(document);
}

beforeEach(startOnAgent);

describe("composer controls", () => {
  it("shows an honest empty state when no providers are signed in", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` }));
    expect(within(screen.getByRole("dialog", { name: labels.modelPicker })).getByText(labels.modelPickerEmpty)).toBeTruthy();
  });

  it("lists signed-in providers, picks with ⌘N while open, sends the pick, and keeps it per thread", async () => {
    const sends: unknown[] = [];
    render(<App data={withProviders({ sendChatMessage: async (_id, _text, onDelta, selection) => { sends.push(selection); onDelta("ok"); return { id: "r", role: "assistant", markdown: "ok", createdAt: at }; } })} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    const button = await screen.findByRole("button", { name: `${labels.modelPicker}: Fable 5.2 ${"Medium"} · Claude · ${labels.modelBillingUnknown}` });
    fireEvent.click(button);
    const picker = within(screen.getByRole("dialog", { name: labels.modelPicker }));
    // Signed-out providers stay off the rail; one "Other AIs…" item leads to Settings.
    expect(picker.queryByRole("button", { name: "Gemini" })).toBeNull();
    expect(picker.getByRole("button", { name: labels.modelOtherAis })).toBeTruthy();
    fireEvent.click(picker.getByRole("button", { name: "Codex" }));
    expect(picker.getByText("GPT-6.2 Sol")).toBeTruthy();
    fireEvent.click(picker.getByRole("button", { name: "Claude" }));
    // ⌘2 picks the second model while the picker is open, not the second thread.
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: labels.modelPicker })).toBeNull());
    expect(screen.getByText("Keep the release notes short")).toBeTruthy();
    expect(screen.getByRole("button", { name: `${labels.modelPicker}: Opus 5.5 ${"High"} · Claude · ${labels.modelBillingUnknown}` })).toBeTruthy();
    // The pick rides along with the next turn, as the contract's ChatSelection.
    fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "Go" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await waitFor(() => expect(sends.at(-1)).toEqual({ provider: "claude", model: "opus-5.5", reasoningLevel: "high", speed: undefined, accessMode: "approval-required", interactionMode: "default" }));
    // Closed, ⌘2 switches threads again; the other thread keeps its own default.
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(await screen.findByText("Second body")).toBeTruthy();
    expect(screen.getByRole("button", { name: `${labels.modelPicker}: Fable 5.2 ${"Medium"} · Claude · ${labels.modelBillingUnknown}` })).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(await screen.findByRole("button", { name: `${labels.modelPicker}: Opus 5.5 ${"High"} · Claude · ${labels.modelBillingUnknown}` })).toBeTruthy();
  });

  it("localizes both service tiers in Korean", async () => {
    localStorage.setItem("appLanguage", "ko");
    render(<App data={withProviders()} />);
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(catalogs.ko.modelPicker + ": Fable") }));
    const speed = within(screen.getByRole("radiogroup", { name: catalogs.ko.modelSpeed }));
    expect(speed.getByRole("radio", { name: catalogs.ko.modelSpeedStandard })).toBeTruthy();
    expect(speed.getByRole("radio", { name: catalogs.ko.modelSpeedFast })).toBeTruthy();
  });

  it("keeps the model's full name accessible and says how a turn is paid for unless it is a subscription", async () => {
    render(<App data={withProviders()} />);
    const model = await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: Fable 5.2 Medium · Claude · ${labels.modelBillingUnknown}$`) });
    expect(model.getAttribute("title")).toContain("Fable 5.2 Medium");
    expect(screen.getByText(labels.modelBillingUnknownShort)).toBeTruthy();
  });

  it("is for writing only: nothing in it listens, on a Mac with voice either", async () => {
    const openChat = vi.fn(async () => ({ id: "voice" }));
    render(<App data={withProviders({ talk: {
      openChat, closeChat: async () => {}, prepare: async () => {}, recognize: async () => ({ text: "", language: "en" }),
      speak: async () => {}, stopVoice: async () => {}, onSpeaking: () => () => {},
    } })} />);
    const model = await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: Fable`) });
    const composer = model.closest(".composer") as HTMLElement;
    // Recording starts from the sidebar, and Talk from the notch.
    expect(within(composer).getAllByRole("button")).toEqual([
      within(composer).getByRole("button", { name: labels.attachMenu }), model, within(composer).getByRole("button", { name: labels.send }),
    ]);
    fireEvent.keyDown(window, { key: " ", code: "Space", altKey: true });
    expect(openChat).not.toHaveBeenCalled();
  });

  it("keeps terminal's pressed state in the plus menu and keyboard shortcut", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.attachMenu }));
    const item = within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole("menuitemcheckbox", { name: /terminal/i });
    expect(item.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(item);
    expect(await screen.findByRole("region", { name: labels.terminal })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: labels.attachMenu }));
    expect(within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole("menuitemcheckbox", { name: /terminal/i }).getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("region", { name: labels.terminal })).toBeNull());
  });

  it("opens the plus menu and says attachments are not connected yet", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.attachMenu }));
    const menu = within(screen.getByRole("menu", { name: labels.attachMenu }));
    expect(menu.getByText(labels.attachUnavailable)).toBeTruthy();
    expect((menu.getByRole("menuitem") as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows Remember, Taste and Execute for a selection in a message and reports a missing handler as a failure", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await act(async () => selectText("Keep the release notes short"));
    const bar = within(await screen.findByRole("toolbar", { name: "Selection actions" }));
    expect(bar.getAllByRole("button").map((b) => b.textContent)).toEqual(["📌Remember", "✨Taste", "⚡Execute", labels.quoteReply]);
    fireEvent.click(bar.getByRole("button", { name: /Remember/ }));
    expect((await screen.findByRole("alert")).textContent).toBe(labels.highlightFailed.replace("{action}", "Remember"));
  });

  it("sends Remember and Taste through dispatchGesture and confirms with a toast", async () => {
    const sent: unknown[] = [];
    const data = { ...fixtureData({ listChatThreads: async () => threads }),
      dispatchGesture: async (request: unknown) => { sent.push(request); return { gestureId: "g", acceptedSeq: 1, status: "accepted" }; } } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await act(async () => selectText("Keep the release notes short"));
    fireEvent.click(within(await screen.findByRole("toolbar", { name: "Selection actions" })).getByRole("button", { name: /Taste/ }));
    expect((await screen.findByRole("status")).textContent).toBe(labels.highlightSaved.replace("{action}", "Taste"));
    expect(sent).toMatchObject([{ kind: "highlight", action: "taste", target: { threadId: "one", messageId: "m1", quote: "the rel" } }]);
  });

  it("turns Execute on a highlight into a new running task with the message as context", async () => {
    const requests: unknown[] = [];
    let finishCreation!: () => void;
    const creation = new Promise<void>((resolve) => { finishCreation = resolve; });
    const source = { ...threads[0]!, projectId: "b", worktreePath: "/b-work" };
    const task = { ...source, id: "task", title: "Task", status: "running", messages: [{ id: "brief", role: "user" as const, markdown: "Execute brief", createdAt: at }] };
    const data = fixtureData({
      listProjects: async () => [{ id: "a", title: "Alpha", workspaceRoot: "/a" }],
      listChatThreads: async () => [source, task],
      dispatchGesture: async (request) => { requests.push(request); await creation; return { gestureId: "g", acceptedSeq: 1, status: "accepted", runId: "task" }; },
      createChatThread: async () => { throw new Error("Execute must use the gesture route"); },
    });
    render(<App data={data} />);
    await newChatInProject("Alpha");
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await act(async () => selectText("Keep the release notes short"));
    fireEvent.click(within(await screen.findByRole("toolbar", { name: "Selection actions" })).getByRole("button", { name: /Execute/ }));
    expect(screen.queryByText(labels.executeStarted)).toBeNull();
    await act(async () => finishCreation());
    expect(requests).toMatchObject([{ action: "execute", target: { threadId: "one", messageId: "m1", quote: "the rel", author: "assistant" } }]);
    expect(await screen.findByText("Execute brief")).toBeTruthy();
    // The new task is open and visibly running (its own Working row; the sidebar card says Working too).
    await waitFor(() => expect(document.querySelector(".working-row")).toBeTruthy());
    expect(screen.getByText(labels.executeStarted)).toBeTruthy();
  });
});

describe("stop", () => {
  it("shows Stop task while a reply streams and calls stopChatRun", async () => {
    let finish!: () => void;
    const stopped: string[] = [];
    const data = fixtureData({
      listChatThreads: async () => threads,
      sendChatMessage: (_id, _text, onDelta) => new Promise((resolve) => { onDelta("Working"); finish = () => resolve({ id: "r", role: "assistant", markdown: "Working", createdAt: at }); }),
      stopChatRun: async (id) => { stopped.push(id); finish(); },
    });
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "Go" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    fireEvent.click(await screen.findByRole("button", { name: labels.chatStopTask }));
    await waitFor(() => expect(stopped).toEqual(["one"]));
    expect(await screen.findByRole("button", { name: labels.send })).toBeTruthy();
  });
});

describe("chat motion and work", () => {
  it("reacts to the person's message, shows the eyes while working and lists work rows", async () => {
    let finish!: () => void;
    const data = fixtureData({
      listChatThreads: async () => threads,
      sendChatMessage: (_id, _text, onDelta, _selection, onActivity) => new Promise((resolve) => {
        onActivity?.({ id: "w1", runId: "r", type: "command_execution", status: "running", detail: "ls -la" });
        finish = () => { onDelta("Done"); resolve({ id: "r", role: "assistant", markdown: "Done", createdAt: at }); };
      }),
    });
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "yo" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(await screen.findByRole("img", { name: labels.chatReacted.replace("{reaction}", labels.reactionWave) })).toBeTruthy();
    expect(await screen.findByText(labels.chatWorking)).toBeTruthy();
    expect(document.querySelector(".typing-eyes")).toBeTruthy();
    expect(await screen.findByText("ls -la")).toBeTruthy();
    await act(async () => finish());
  });
});

describe("projects", () => {
  it("adds a folder from the projects menu, starts the next chat in it, and offers a worktree", async () => {
    const projects: { id: string; title: string; workspaceRoot: string }[] = [];
    const created: unknown[] = [];
    const data = { ...fixtureData({
      listChatThreads: async () => threads,
      createChatThread: async (selection) => { created.push(selection); return { id: "p1", title: "x", createdAt: at, updatedAt: at, messages: [] }; },
    }),
      listProjects: async () => projects,
      addProject: async () => { const p = { id: "proj", title: "demo-repo", workspaceRoot: "/Users/me/demo-repo", canWorktree: true }; projects.push(p); return p; },
    } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.projects }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.addProject }));
    fireEvent.click(await screen.findByRole("radio", { name: labels.runInWorktree }));
    fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "run the tests" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await waitFor(() => expect(created).toMatchObject([{ projectId: "proj", workspace: "worktree" }]));
  });

  it("keeps the draft and shows the creation error after a worktree rejection", async () => {
    render(<App data={fixtureData({
      listProjects: async () => [
        { id: "a", title: "Alpha", workspaceRoot: "/a", canWorktree: true },
        { id: "b", title: "Beta", workspaceRoot: "/b", canWorktree: false },
      ],
      createChatThread: async () => { throw new Error("branch moved"); },
    })} />);
    await newChatInProject("Beta");
    expect(screen.getByRole<HTMLButtonElement>("radio", { name: labels.runInWorktree }).disabled).toBe(true);
    await newChatInProject("Alpha");
    fireEvent.click(screen.getByRole("radio", { name: labels.runInWorktree }));
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    expect(await screen.findByText(labels.terminalNoWorktree)).toBeTruthy();
    const field = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    fireEvent.input(field, { target: { value: "keep my work" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await screen.findByText(labels.chatCreateError);
    expect(field.value).toBe("keep my work");
    expect(field.disabled).toBe(false);
  });

  it.each(["timeout", "unmount"])("ends a project fetch that hangs on %s, and asks again only while the app is open", async (reason) => {
    vi.useFakeTimers();
    const signals: AbortSignal[] = [];
    const { unmount } = render(<App data={fixtureData({
      listProjects: (signal) => new Promise((_, reject) => {
        if (!signal) throw new Error("missing signal");
        signals.push(signal);
        signal.addEventListener("abort", () => reject(new Error("cancelled")));
      }),
    })} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(signals.map((signal) => signal.aborted)).toEqual([false]);
    if (reason === "unmount") unmount();
    await act(async () => { await vi.advanceTimersByTimeAsync(8000); });
    expect(signals.map((signal) => signal.aborted)).toEqual(reason === "unmount" ? [true] : [true, false]);
  });

  it("asks again about a project added elsewhere when reading the list failed", async () => {
    vi.useFakeTimers();
    const rows: ChatThread[] = [];
    let down = false;
    const listProjects = vi.fn(async () => { if (down) throw new Error("engine starting"); return rows.length ? [{ id: "b", title: "Beta", workspaceRoot: "/b" }] : []; });
    render(<App data={fixtureData({ listChatThreads: async () => structuredClone(rows), listProjects })} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
    down = true;
    rows.push({ ...threads[0]!, id: "phone", title: "From the phone", projectId: "b" });
    // The poll that finds the chat, and every try of the look it starts.
    await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3500); });
    expect(listProjects.mock.calls.length).toBeGreaterThanOrEqual(4);
    down = false;
    await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
    fireEvent.click(screen.getByRole("button", { name: labels.projects }));
    expect(screen.getByRole("menuitem", { name: "Beta" })).toBeTruthy();
    const calls = listProjects.mock.calls.length;
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(listProjects).toHaveBeenCalledTimes(calls);
  });

  it("asks again about a project added elsewhere while an earlier request was under way", async () => {
    vi.useFakeTimers();
    const rows: ChatThread[] = [];
    const projects = [{ id: "a", title: "Alpha", workspaceRoot: "/a" }];
    let answer = () => {};
    const listProjects = vi.fn(async () => {
      const read = [...projects];
      if (rows.length === 1) await new Promise<void>((resolve) => { answer = resolve; });
      return read;
    });
    render(<App data={fixtureData({ listChatThreads: async () => structuredClone(rows), listProjects })} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    // The poll finds a chat of no project, so the list is read. The answer takes a while.
    rows.push({ ...threads[0]!, projectId: "scratch" });
    await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
    expect(listProjects).toHaveBeenCalledTimes(2);
    projects.push({ id: "b", title: "Beta", workspaceRoot: "/b" });
    rows.push({ ...threads[0]!, id: "phone", title: "From the phone", projectId: "b" });
    await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
    expect(listProjects).toHaveBeenCalledTimes(2);
    answer();
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    fireEvent.click(screen.getByRole("button", { name: labels.projects }));
    expect(screen.getByRole("menuitem", { name: "Beta" })).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(listProjects).toHaveBeenCalledTimes(3);
  });

  it("learns a project added elsewhere with the first chat in it, and asks only once about a chat without one", async () => {
    vi.useFakeTimers();
    const rows: ChatThread[] = [{ ...threads[0]!, projectId: "scratch" }];
    const projects = [{ id: "a", title: "Alpha", workspaceRoot: "/a" }];
    const listProjects = vi.fn(async () => [...projects]);
    render(<App data={fixtureData({ listChatThreads: async () => structuredClone(rows), listProjects })} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
    // The first read, and one for the project the list never names.
    expect(listProjects).toHaveBeenCalledTimes(2);
    projects.push({ id: "b", title: "Beta", workspaceRoot: "/b" });
    rows.push({ ...threads[0]!, id: "phone", title: "From the phone", projectId: "b" });
    await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
    expect(listProjects).toHaveBeenCalledTimes(3);
    fireEvent.click(screen.getByRole("button", { name: labels.projects }));
    expect(screen.getByRole("menuitem", { name: "Beta" })).toBeTruthy();
  });

  it("shows changed files with counts, the diff on demand, and editor actions", async () => {
    const opened: string[] = [];
    const revealed: string[] = [];
    const changed = { ...threads[0], projectId: "proj", changes: [{ path: "src/app.ts", additions: 4, deletions: 1 }] } as ChatThread;
    const data = { ...fixtureData({ listChatThreads: async () => [changed], readChatThread: async () => changed }),
      listProjects: async () => [{ id: "proj", title: "demo-repo", workspaceRoot: "/r" }],
      threadDiff: async () => ({ diff: "@@ -1 +1 @@\n-old\n+new", repositories: [] }),
      openInEditor: async (id: string) => { opened.push(id); },
      revealInFinder: async (id: string) => { revealed.push(id); },
    } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    const files = within(await screen.findByRole("region", { name: labels.changedFiles }));
    expect(files.getByText("src/app.ts")).toBeTruthy();
    fireEvent.click(files.getByRole("button", { name: labels.viewDiff }));
    expect(await files.findByText("+new", { exact: false })).toBeTruthy();
    fireEvent.click(files.getByRole("button", { name: labels.openInEditor }));
    await waitFor(() => expect(opened).toEqual(["one"]));
    fireEvent.click(files.getByRole("button", { name: labels.revealInFinder }));
    expect(revealed).toEqual(["one"]);
  });
});

describe("terminal and documents", () => {
  beforeEach(() => {
    // jsdom has no matchMedia; xterm reads it for the device pixel ratio.
    window.matchMedia ??= ((query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} })) as unknown as typeof window.matchMedia;
    globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
  });
  it("toggles the thread terminal with the button and ⌘J", async () => {
    const opened: string[] = [];
    const data = { ...fixtureData({ listChatThreads: async () => threads }),
      openTerminal: (id: string) => { opened.push(id); return { write() {}, resize() {}, close() {} }; } } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await openTerminalFromMenu();
    expect(await screen.findByRole("region", { name: labels.terminal })).toBeTruthy();
    expect(opened).toEqual(["one"]);
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("region", { name: labels.terminal })).toBeNull());
  });

  it("opens the selected project terminal before the first message", async () => {
    const opened: string[] = [];
    render(<App data={fixtureData({
      listProjects: async () => [{ id: "a", title: "Alpha", workspaceRoot: "/repos/Alpha" }],
      openTerminal: (id) => { opened.push(id); return { write() {}, resize() {}, close() {} }; },
    })} />);
    await newChatInProject("Alpha");
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    expect(within(await screen.findByRole("region", { name: labels.terminal })).getByTitle("/repos/Alpha")).toBeTruthy();
    expect(opened).toEqual(["project:a"]);
  });

  it("offers a fresh session when the terminal disconnects", async () => {
    const sessions: Array<(reason: "exit" | "error") => void> = [];
    render(<App data={fixtureData({
      openTerminal: (_id, _size, _output, end) => {
        sessions.push(end);
        return { write() {}, resize() {}, close() {} };
      },
    })} />);
    await openTerminalFromMenu();
    act(() => sessions[0]!("error"));
    expect(await screen.findByText(labels.terminalDisconnected)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: labels.terminalReconnect }));
    expect(sessions).toHaveLength(2);
    expect(screen.queryByText(labels.terminalDisconnected)).toBeNull();
  });

  it("opens a linked .md file in the side panel, rendered, with a Source toggle and live reload", async () => {
    let body = "# Plan\n\n- [x] Ship it\n\n| A | B |\n|---|---|\n| 1 | 2 |";
    let mtime = 1;
    const linked: ChatThread[] = [{ ...threads[0]!, messages: [{ id: "m1", role: "assistant", markdown: "Wrote [the plan](docs/plan.md).", createdAt: at }] }];
    const data = { ...fixtureData({ listChatThreads: async () => linked }),
      readMarkdownFile: async (path: string) => ({ path: `/repo/${path}`, markdown: body, mtimeMs: mtime }) } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    fireEvent.click(await screen.findByText("the plan"));
    const panel = within(await screen.findByRole("complementary", { name: `${labels.mdPanel}: plan.md` }));
    expect(await panel.findByRole("heading", { name: "Plan" })).toBeTruthy();
    expect(panel.getByRole("table")).toBeTruthy();
    expect(panel.queryByRole("textbox")).toBeNull();
    fireEvent.click(panel.getByRole("radio", { name: labels.mdSource }));
    expect(panel.getByText(/# Plan/)).toBeTruthy();
    fireEvent.click(panel.getByRole("radio", { name: labels.mdRendered }));
    body = "# Plan v2"; mtime = 2;
    expect(await panel.findByRole("heading", { name: "Plan v2" }, { timeout: 4000 })).toBeTruthy();
  });
});

const mixed = [
  { id: "codex", name: "Codex", available: true, authStatus: "authenticated", accessModes: ["approval-required", "full-access"], defaultMode: "full-access", models: [
    "GPT-6.2-Sol · Subscription", "GPT-6.2-Sol · API", "GPT-6.2-Astra · API", "GPT-6.1-Sol · Subscription"].map((name) => ({ id: name, name,
    reasoningLevels: ["low", "medium", "high", "xhigh", "max"].map((id) => ({ id, name: id, isDefault: id === "medium" })), speedTiers: [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }] })) },
  { id: "gemini", name: "Gemini", available: false, authStatus: "unauthenticated", accessModes: [], models: [{ id: "g", name: "Gemini 3", reasoningLevels: [], speedTiers: [] }] },
] satisfies ChatProvider[];
const mixedData = () => ({ ...fixtureData({ listChatThreads: async () => threads }), listChatProviders: async () => mixed }) as DesktopData;
async function openMixed() {
  render(<App data={mixedData()} />);
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: GPT-6.2-Sol`) }));
  return within(screen.getByRole("dialog", { name: labels.modelPicker }));
}

describe("calm model picker", () => {
  it("shows current models once, tags API-only rows, and leaves signed-out providers and access modes out", async () => {
    const picker = await openMixed();
    expect(picker.getAllByRole("option").map((o) => o.textContent?.replace(/⌘\d|★|☆/g, "").trim())).toEqual(["GPT-6.2-Sol", "GPT-6.2-Astra" + labels.modelBillingMeteredShort]);
    expect(picker.queryByRole("button", { name: "Gemini" })).toBeNull();
    expect(picker.queryByText(labels.modelAccessApproval)).toBeNull();
    expect(picker.queryByRole("radiogroup", { name: labels.modelAccess })).toBeNull();
    expect(picker.getByRole("radiogroup", { name: labels.modelSpeed })).toBeTruthy();
  });

  it("shows Low / Medium / High with More for the rest of the reasoning levels", async () => {
    const picker = await openMixed();
    const group = within(picker.getByRole("radiogroup", { name: labels.modelReasoning }));
    expect(group.getAllByRole("radio").map((r) => r.textContent)).toEqual([labels.modelLevelLow, labels.modelLevelMedium, labels.modelLevelHigh]);
    expect(group.getByRole("radio", { name: labels.modelLevelMedium }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(picker.getByRole("button", { name: labels.modelReasoningMore }));
    expect(within(picker.getByRole("radiogroup", { name: labels.modelReasoning })).getAllByRole("radio")).toHaveLength(5);
  });

  it("reveals older generations with Show all models, and search finds them without it", async () => {
    const picker = await openMixed();
    fireEvent.click(picker.getByRole("button", { name: labels.modelShowAll }));
    expect(picker.getAllByRole("option")).toHaveLength(4);
    fireEvent.click(picker.getByRole("button", { name: labels.modelShowLess }));
    expect(picker.getAllByRole("option")).toHaveLength(2);
    fireEvent.change(picker.getByRole("searchbox"), { target: { value: "6.1" } });
    expect(picker.getAllByRole("option")).toHaveLength(1);
  });

  it("numbers only the visible rows for ⌘N", async () => {
    const picker = await openMixed();
    expect(picker.getAllByRole("option").map((o) => o.querySelector("kbd")?.textContent)).toEqual(["⌘1", "⌘2"]);
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    await waitFor(() => expect(screen.getByRole("button", { name: new RegExp(`^${labels.modelPicker}: GPT-6.2-Astra`) })).toBeTruthy());
  });

  it("sends full access by default and the advanced mode from Settings", async () => {
    const sends: unknown[] = [];
    const data = { ...mixedData(), sendChatMessage: async (_i: string, _t: string, onDelta: (d: string) => void, selection: unknown) => { sends.push(selection); onDelta("ok"); return { id: "r", role: "assistant" as const, markdown: "ok", createdAt: at }; } } as DesktopData;
    localStorage.setItem("arcaAccessMode", "approval-required");
    try {
      render(<App data={data} />);
      fireEvent.input(await screen.findByRole("textbox", { name: labels.talkToArca }), { target: { value: "Go" } });
      fireEvent.click(screen.getByRole("button", { name: labels.send }));
      await waitFor(() => expect(sends.at(-1)).toMatchObject({ accessMode: "approval-required" }));
    } finally { localStorage.removeItem("arcaAccessMode"); }
  });
});

describe("model labels follow the UI language", () => {
  it("translates the gateway subscription marker and Arca-known option names, and leaves other names as reported", () => {
    const en = (key: keyof typeof labels) => catalogs.en[key];
    const ko = (key: keyof typeof labels) => catalogs.ko[key];
    expect(modelLabel("GPT-6.2-Sol · 구독", en)).toBe("GPT-6.2-Sol · Subscription");
    expect(modelLabel("GPT-6.2-Sol · subscription", ko)).toBe("GPT-6.2-Sol · 구독");
    expect(modelLabel("GPT-6.2-Sol · API", en)).toBe("GPT-6.2-Sol · API");
    expect(modelLabel("Opus 5.5", ko)).toBe("Opus 5.5");
  });
});

it("steps effort with ⌘⇧E and opens the picker with ⌘⇧M", async () => {
  const chosen: (string | undefined)[] = [];
  const open = vi.fn();
  const provider = { id: "codex", name: "Codex", driver: "codex", available: true, authStatus: "authenticated" as const, accessModes: ["full-access"],
    models: [{ id: "m", name: "GPT", isDefault: true, speedTiers: [], reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium", isDefault: true }, { id: "high", name: "High" }] }] };
  const { ModelPicker } = await import("../components/ModelPicker");
  render(<LanguageProvider><ModelPicker data={fixtureData({ listChatProviders: async () => [provider] })} threadId={null} open={false} onOpenChange={open}
    onSelection={(s) => chosen.push(s?.reasoningLevel)} /></LanguageProvider>);
  await waitFor(() => expect(chosen.at(-1)).toBe("medium"));
  fireEvent.keyDown(window, { key: "e", metaKey: true, shiftKey: true });
  await waitFor(() => expect(chosen.at(-1)).toBe("high"));
  expect(screen.getByText("Effort: High")).toBeTruthy();
  fireEvent.keyDown(window, { key: "e", metaKey: true, shiftKey: true });
  await waitFor(() => expect(chosen.at(-1)).toBe("low"));
  fireEvent.keyDown(window, { key: "m", metaKey: true, shiftKey: true });
  expect(open).toHaveBeenCalledWith(true);
});
