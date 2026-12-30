// The main chat: messages Arca starts look like any reply, with one small line that says why; work it
// hands off is a card under that reply; and the daemon, not this window, decides which chat it is.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { TaskCard } from "../components/Captain";
import { eventReason, reasonLine } from "../data/briefings";
import type { ArcaReason, CaptainRun, CaptainTask, ChatMessage, ChatProvider, ChatThread, DesktopData, ThreadMap } from "../data/contract";
import { catalogs } from "../strings/catalog";
import type { StringKey } from "../strings/catalog";
import { fixtureData, startOnAgent } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-22T00:30:00Z";
const later = "2026-12-22T00:31:00Z";
const MAIN = "a".repeat(64), WORK = "b".repeat(64), OTHER = "c".repeat(64);
const say = (id: string, markdown: string, more: Partial<ChatMessage> = {}): ChatMessage => ({ id, role: "assistant", markdown, createdAt: at, ...more });
const chat = (id: string, title: string, messages: ChatMessage[], more: Partial<ChatThread> = {}): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, provider: "codex", model: "gpt-6.2-sol", messages, ...more });
const task = (more: Partial<CaptainTask> = {}): CaptainTask => ({
  title: "Compare plans", emoji: "🔎", projectId: "", provider: "codex", model: "gpt-6.2-sol", threadId: WORK, status: "running", summary: null, commit: null, after: [],
  startedAt: at, endedAt: null, needsYou: false, step: null, ...more,
});
const run = (replyId: string, tasks: CaptainTask[], id = `task:${replyId}:0`): CaptainRun =>
  ({ id, mainThreadId: MAIN, title: tasks[0]!.title, createdAt: at, replyId, tasks });
const map = (captain: CaptainRun[] = []): ThreadMap => ({ threads: [], overlaps: [], models: {}, captain });

/** The agent opens on its main chat. */
function open(threads: ChatThread[], more: Partial<DesktopData> = {}) {
  startOnAgent();
  return render(<App data={fixtureData({ listChatThreads: async () => threads, readChatThread: async (id) => structuredClone(threads.find((row) => row.id === id)!), ...more })} />);
}
const row = (text: string) => screen.getByText(text).closest("li")!;

describe("a message Arca starts", () => {
  const news = "**Estimate** is due Thursday.\n\n→ Want me to draft it?";
  const reasons: ArcaReason[] = [{ kind: "recording", title: "Estimate meeting", outcome: "notes" }];

  it("is an ordinary reply with the reason in one small line next to the time", async () => {
    open([chat(MAIN, "Arca", [
      say("u", "Morning", { role: "user", runId: "r" }), say("reply", "Hi there.", { runId: "r" }),
      say("arca", news, { createdAt: later, reasons, runId: null }),
    ], { isMain: true })]);
    const own = (await screen.findByText("→ Want me to draft it?")).closest("li")!;
    const why = within(own).getByText(labels.arcaWhyRecordingTitled.replace("{title}", "Estimate meeting"));
    const line = why.closest(".chat-time")!;
    expect(line.querySelector("time")?.getAttribute("datetime")).toBe(later);
    // The same row and bubble as a reply, and nothing around them.
    const shape = (li: Element) => [li.getAttribute("data-role"), li.querySelector(".chat-bubble")?.className, li.querySelector(".chat-bubble")?.getAttribute("style")];
    expect(shape(own)).toEqual(shape(row("Hi there.")));
    expect(within(own).queryByText(labels.me)).toBeNull();
    // A reply of the same minute has no line of its own, and its reason is nowhere else.
    expect(row("Hi there.").querySelector(".chat-time")).toBeNull();
    // An offer is text the person answers in their own words.
    expect(within(own).queryByRole("button", { name: /draft/i })).toBeNull();
  });

  it("names what happened, at most two things, and counts the rest", () => {
    const t = (key: StringKey) => labels[key];
    const titled = (key: StringKey, title: string) => labels[key].replace("{title}", title);
    expect(reasonLine([{ kind: "morning" }], t)).toBe(labels.arcaWhyMorning);
    expect(reasonLine([{ kind: "recording", outcome: "transcript" }], t)).toBe(labels.arcaWhyTranscript);
    expect(reasonLine([{ kind: "deadline", title: "$& report" }], t)).toBe(titled("arcaWhyDeadlineTitled", "$$& report"));
    expect(reasonLine([{ kind: "task", title: "Plans", outcome: "done" }, { kind: "task", title: "Site", outcome: "failed" }], t))
      .toBe(`${titled("arcaWhyDoneTitled", "Plans")} · ${titled("arcaWhyFailedTitled", "Site")}`);
    expect(reasonLine([{ kind: "morning" }, { kind: "recording", title: "A" }, { kind: "recording", title: "B" }, { kind: "task" }], t))
      .toBe(`${labels.arcaWhyMorning} · ${titled("arcaWhyRecordingTitled", "A")} · ${labels.arcaWhyMore.replace("{count}", "2")}`);
  });

  it("explains only the reasons it knows, whatever the daemon calls them", () => {
    const t = (key: StringKey) => labels[key];
    const dropped = (reason: string) => eventReason({ id: "e", kind: "task", status: "dropped", reason, createdAt: at, settledAt: at, messageId: null }, t);
    expect(dropped("late")).toBe(labels.briefingWhyLate);
    for (const other of ["toString", "constructor", "status-503"]) expect(dropped(other)).toBeNull();
  });

  it("keeps a list of options as text in the main chat, while other chats still get buttons", async () => {
    const list = "Which one first?\n\n1. The estimate\n2. The landing page";
    open([chat(MAIN, "Arca", [say("m", list)], { isMain: true }), chat(OTHER, "Plans", [say("o", list)])]);
    await screen.findByText("The estimate");
    expect(screen.queryByRole("button", { name: /The estimate/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Plans" }));
    expect(await screen.findByRole("button", { name: /The estimate/ })).toBeTruthy();
  });
});

describe("what the main chat does not show", () => {
  it("a turn that had nothing to say leaves no row, no empty bubble and no unread mark", async () => {
    // The daemon keeps a quiet turn to itself, so the list and the chat come without it.
    open([chat(MAIN, "Arca", [say("u", "Hi", { role: "user", runId: "r" }), say("a", "Hello.", { runId: "r" })],
      { isMain: true, lastVisitedAt: at, latestRun: { id: "r", status: "completed", completedAt: at } })]);
    await screen.findByText("Hello.");
    expect(document.querySelectorAll(".thread-messages > li")).toHaveLength(2);
    expect(screen.queryByText(labels.threadStatusCompleted)).toBeNull();
    expect(document.body.textContent).not.toContain("[[quiet]]");
  });

  it("a reply that only handed work off is the card alone, without an empty bubble", async () => {
    open([chat(MAIN, "Arca", [say("u", "Compare the plans", { role: "user", runId: "r" }), say("handed", "", { runId: "r" })], { isMain: true })],
      { threadMap: async () => map([run("handed", [task()])]) });
    const card = await screen.findByRole("button", { name: /Compare plans/ });
    const li = card.closest("li")!;
    expect(li.querySelector(".chat-bubble")).toBeNull();
    expect(within(li).queryByRole("button", { name: labels.copyMessage })).toBeNull();
  });
});

describe("a task card", () => {
  beforeEach(() => { vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] }); vi.setSystemTime(Date.parse(at) + 247_000); });
  afterEach(() => vi.useRealTimers());
  const show = (more: Partial<CaptainTask>) => {
    const onOpen = vi.fn();
    const view = render(<TaskCard task={task(more)} onOpen={onOpen} />);
    const card = view.container.querySelector<HTMLElement>(".task-card")!;
    return { ...view, onOpen, card, state: () => card.querySelector(".task-state")!.textContent };
  };

  it("shows how long it works and the newest step", () => {
    const { card, state } = show({ step: { type: "web_search", title: null, detail: "Riverside plans" } });
    expect(card.textContent).toContain("🔎");
    expect(card.dataset.status).toBe("running");
    expect(state()).toBe(`${labels.taskRunning} · 4:07 · ${labels.workWebSearch} Riverside plans`);
    act(() => { vi.advanceTimersByTime(1_000); });
    expect(state()).toContain("4:08");
    act(() => { vi.advanceTimersByTime(3_600_000); });
    expect(state()).toContain("1:04:08");
  });

  it.each([
    ["waiting", { status: "waiting", threadId: null, startedAt: null }, labels.taskWaiting],
    ["needsYou", { needsYou: true, step: { type: "command_execution", title: null, detail: "git push" } }, labels.needsYou],
    ["done", { status: "done", endedAt: "2026-12-22T00:31:00Z" }, `${labels.taskDone} · 3m ago`],
    ["done", { status: "done", endedAt: "2026-12-22T00:33:50Z" }, `${labels.taskDone} · just now`],
    ["done", { status: "done", endedAt: "2026-12-17T00:31:00Z" }, `${labels.taskDone} · 5d ago`],
    ["failed", { status: "failed", endedAt: "2026-12-22T00:31:00Z" }, `${labels.taskFailed} · 3m ago`],
    ["stopped", { status: "stopped", endedAt: "2026-12-22T00:31:00Z" }, `${labels.taskStopped} · 3m ago`],
  ] as const)("shows the state %s", (state, more, text) => {
    const shown = show(more as Partial<CaptainTask>);
    expect(shown.card.dataset.status).toBe(state);
    expect(shown.state()).toBe(text);
  });

  it("has no buttons inside; the whole card opens the thread once there is one", () => {
    const working = show({});
    expect(working.card.tagName).toBe("BUTTON");
    expect(working.card.querySelector("button")).toBeNull();
    fireEvent.click(working.card);
    expect(working.onOpen).toHaveBeenCalledExactlyOnceWith(WORK);
    const early = show({ status: "waiting", threadId: null });
    expect(early.card.tagName).toBe("DIV");
    fireEvent.click(early.card);
    expect(early.onOpen).not.toHaveBeenCalled();
  });
});

it("cards stand under the reply that handed the work off, change only their state, and the result is a bubble", async () => {
  let shown = map([run("two", [task({ title: "Write headlines", emoji: null })], "task:two:1"), run("two", [task({ title: "Draft the estimate" })]), run("one", [task({ title: "Older work", status: "done", endedAt: at })])]);
  const thread = chat(MAIN, "Arca", [say("one", "On it."), say("two", "Both, then.")], { isMain: true });
  let changed: ((id: string) => void) | undefined;
  open([thread], {
    threadMap: async () => shown,
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: () => () => {}, onQuestionsChanged: (listener) => { changed = listener; return () => {}; } },
  });
  await screen.findByText("Both, then.");
  const cards = () => [...document.querySelectorAll(".thread-messages > li")].map((li) => [...li.querySelectorAll(".task-card strong")].map((x) => x.textContent));
  await waitFor(() => expect(cards()).toEqual([["Older work"], ["Draft the estimate", "Write headlines"]]));

  // The work ends: the same card says so, and Arca's report arrives below as a message of its own.
  shown = map([run("two", [task({ title: "Draft the estimate", status: "done", endedAt: at })])]);
  thread.messages.push(say("report", "The draft is ready.", { reasons: [{ kind: "task", title: "Draft the estimate", outcome: "done" }], runId: null }));
  await act(async () => changed!(MAIN));
  await screen.findByText("The draft is ready.");
  await waitFor(() => expect(cards()).toEqual([[], ["Draft the estimate"], []]));
  expect(document.querySelector(".task-card")!.getAttribute("data-status")).toBe("done");
  expect(row("The draft is ready.").querySelector(".chat-bubble")).toBeTruthy();
});

it("a file a reply links to opens beside the chat", async () => {
  const path = "/profile/engine/scratch/plans/요금제 비교.csv";
  const readWorkspaceFile = vi.fn<NonNullable<DesktopData["readWorkspaceFile"]>>(async () =>
    ({ path, relativePath: "요금제 비교.csv", kind: "text", text: "plan,price\nB,9\n", truncated: false, size: 16, mtimeMs: 1 }));
  open([chat(OTHER, "Plans", [say("made", `[요금제 비교](<${path}>) 만들었어요.`)])],
    { readWorkspaceFile, readMarkdownFile: async () => { throw new Error("not a document"); } });
  fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
  fireEvent.click(await screen.findByRole("link", { name: "요금제 비교" }));
  expect(await screen.findByRole("columnheader", { name: "price" })).toBeTruthy();
  expect(readWorkspaceFile).toHaveBeenCalledWith(path, OTHER);
});

it("a click on a card opens its thread, where the handed-over instructions are not the person's words", async () => {
  open([
    chat(MAIN, "Arca", [say("reply", "I'll compare them.")], { isMain: true }),
    chat(WORK, "Compare plans", [say("w", "Compare plans A and B", { role: "user", handedOff: true })]),
  ], { threadMap: async () => map([run("reply", [task()])]) });
  fireEvent.click(await screen.findByRole("button", { name: /Compare plans.*Working/ }));
  expect(await screen.findByText(labels.handedOffFrom)).toBeTruthy();
  // ↑ brings back what the person typed; they did not type this.
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.keyDown(editor, { key: "ArrowUp" });
  expect(editor.value).toBe("");
});

describe("which chat is the main one", () => {
  const prefs = () => JSON.parse(localStorage.getItem("arcaSidebarPrefs") ?? "{}") as { mainThread?: string | null };

  it("the window hands its earlier choice over once and then follows the daemon", async () => {
    localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: OTHER }));
    const claimMainChat = vi.fn<NonNullable<DesktopData["claimMainChat"]>>(async () => ({ threadId: MAIN }));
    const listChatThreads = vi.fn(async () => [chat(MAIN, "Arca", [say("m", "Hi")], { isMain: true }), chat(OTHER, "Plans", [say("o", "Hello")])]);
    open([], { claimMainChat, listChatThreads });
    await waitFor(() => expect(prefs().mainThread).toBe(MAIN));
    // The former choice is an ordinary thread from then on.
    expect(await screen.findByRole("button", { name: "Plans" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Arca" })).toBeNull();
    await waitFor(() => expect(listChatThreads.mock.calls.length).toBeGreaterThan(1), { timeout: 6_000 });
    expect(claimMainChat.mock.calls).toEqual([[OTHER]]);
  }, 10_000);

  it("a chat titled like the main one is the choice of a window that saved none", async () => {
    const claimMainChat = vi.fn<NonNullable<DesktopData["claimMainChat"]>>(async (threadId) => ({ threadId }));
    open([chat(OTHER, "메인 관제", [say("o", "Hello")])], { claimMainChat });
    await waitFor(() => expect(prefs().mainThread).toBe(OTHER));
    expect(claimMainChat).toHaveBeenCalledExactlyOnceWith(OTHER);
  });

  it("a main chat the daemon started itself opens where the person waits, and leaves what is being typed alone", async () => {
    const plans = chat(OTHER, "Plans", [say("o", "Hello")]);
    const run = async (typed: string) => {
      let threads = [plans];
      let changed: ((id: string) => void) | undefined;
      const view = open([], {
        claimMainChat: async () => ({ threadId: null }), listChatThreads: async () => threads, readChatThread: async (id) => structuredClone(threads.find((row) => row.id === id)!),
        chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: () => () => {}, onQuestionsChanged: (listener) => { changed = listener; return () => {}; } },
      });
      await screen.findByRole("button", { name: "Plans" });
      const editor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
      if (typed) fireEvent.input(editor, { target: { value: typed } });
      threads = [chat(MAIN, "Arca", [say("m", "Good morning")], { isMain: true, lastVisitedAt: at, latestRun: { id: "arca:m", status: "completed", completedAt: later } }), plans];
      await act(async () => changed!(MAIN));
      await waitFor(() => expect(prefs().mainThread).toBe(MAIN));
      return { ...view, editor };
    };
    const { unmount } = await run("");
    expect(await screen.findByText("Good morning")).toBeTruthy();
    unmount();
    localStorage.clear();
    const { editor } = await run("Plan my day");
    // The Agent entry says that there is something new.
    fireEvent.click(await screen.findByRole("button", { name: labels.agentUnread }));
    expect(await screen.findByText("Good morning")).toBeTruthy();
    expect(editor.value).toBe("Plan my day");
  });

  it("the first message of a new main chat asks the daemon for it", async () => {
    const createChatThread = vi.fn<DesktopData["createChatThread"]>(async () => chat(MAIN, "Arca", [], { isMain: true }));
    open([], { createChatThread, claimMainChat: async () => ({ threadId: null }) });
    const editor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    fireEvent.input(editor, { target: { value: "Plan my day" } });
    fireEvent.keyDown(editor, { key: "Enter" });
    await waitFor(() => expect(createChatThread).toHaveBeenCalledOnce());
    expect(createChatThread.mock.calls[0]![0]).toMatchObject({ main: true });
    await waitFor(() => expect(prefs().mainThread).toBe(MAIN));
  });
});

describe("the model Arca writes first on", () => {
  // No subscription: every model here bills by use.
  const provider = (id: string): ChatProvider => ({
    id, driver: id, name: id, available: true, state: "ready", authStatus: "authenticated", subscription: false,
    models: [{ id: `${id}-m`, name: `${id} model`, reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], defaultMode: "full-access",
  });
  const setup = (threads: ChatThread[]) => {
    const pickMainModel = vi.fn<NonNullable<DesktopData["pickMainModel"]>>(async () => {});
    open(threads, { pickMainModel, listChatProviders: async () => [provider("codex"), provider("claude")], claimMainChat: async (threadId) => ({ threadId }) });
    return pickMainModel;
  };
  const pick = async (id: string, from = labels.modelPickerNone) => {
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: ${from}`) }));
    fireEvent.click(await screen.findByRole("button", { name: id }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${id} model`) }));
  };
  const picked = (id: string) => ({ provider: id, model: `${id}-m`, allowMetered: true });

  it("is the one picked in the main chat, told before a message goes out on it", async () => {
    const threads = [chat(MAIN, "Arca", [say("m", "Hi")], { isMain: true, provider: "codex", model: "codex-m" })];
    const told = setup(threads);
    await screen.findByText(labels.chatPickBilling);
    expect(told).not.toHaveBeenCalled();
    await pick("claude");
    await waitFor(() => expect(told.mock.calls).toEqual([[picked("claude")]]));
  });

  it("is the last one picked, also when the daemon takes longer over the one before", async () => {
    let answer = () => {};
    let kept = "";
    const pickMainModel = async (pick: { provider: string }) => {
      if (pick.provider === "codex") await new Promise<void>((resolve) => { answer = resolve; });
      kept = pick.provider;
    };
    open([chat(MAIN, "Arca", [say("m", "Hi")], { isMain: true, provider: "codex", model: "codex-m" })],
      { pickMainModel, listChatProviders: async () => [provider("codex"), provider("claude")] });
    await pick("codex");
    await pick("claude", "codex model");
    await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: claude model`) });
    await act(async () => { answer(); });
    await waitFor(() => expect(kept).toBe("claude"));
  });

  it("is never the one picked in another chat", async () => {
    localStorage.setItem(`arcaThreadModel:${OTHER}`, JSON.stringify({ ...picked("codex"), allowedBy: "local" }));
    const told = setup([chat(MAIN, "Arca", [say("m", "Hi")], { isMain: true }), chat(OTHER, "Plans", [say("o", "Hello")])]);
    fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
    await screen.findByText("Hello");
    await waitFor(() => expect(screen.queryByText(labels.chatPickBilling)).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: labels.agent }));
    await screen.findByText("Hi");
    await screen.findByText(labels.chatPickBilling);
    expect(told).not.toHaveBeenCalled();
  });

  it("is told again when a main chat opens whose model was picked before", async () => {
    localStorage.setItem(`arcaThreadModel:${MAIN}`, JSON.stringify({ ...picked("codex"), allowedBy: "local" }));
    const told = setup([chat(MAIN, "Arca", [say("m", "Hi")], { isMain: true, provider: "codex", model: "codex-m" })]);
    await waitFor(() => expect(told.mock.calls).toEqual([[picked("codex")]]));
  });

  it("counts for the main chat that starts here, also after a plain new chat was on view", async () => {
    const told = setup([]);
    await screen.findByText(labels.chatPickBilling);
    fireEvent.click(within(screen.getByRole("region", { name: labels.recentChats })).getByRole("button", { name: labels.newChat }));
    fireEvent.click(screen.getByRole("button", { name: labels.agent }));
    await pick("claude");
    await waitFor(() => expect(told.mock.calls).toEqual([[picked("claude")]]));
  });

  it("counts for a main chat that does not exist yet, and stays picked in the one Arca then starts", async () => {
    let threads: ChatThread[] = [];
    let changed: ((id: string) => void) | undefined;
    const pickMainModel = vi.fn<NonNullable<DesktopData["pickMainModel"]>>(async () => {});
    open([], { pickMainModel, listChatProviders: async () => [provider("codex")], claimMainChat: async () => ({ threadId: null }),
      listChatThreads: async () => threads, readChatThread: async (id) => structuredClone(threads.find((row) => row.id === id)!),
      chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: () => () => {}, onQuestionsChanged: (listener) => { changed = listener; return () => {}; } } });
    await screen.findByText(labels.chatPickBilling);
    await pick("codex");
    await waitFor(() => expect(pickMainModel.mock.calls).toEqual([[picked("codex")]]));
    threads = [chat(MAIN, "Arca", [say("m", "Your recording is ready")], { isMain: true, provider: "codex", model: "codex-m" })];
    await act(async () => changed!(MAIN));
    expect(await screen.findByText("Your recording is ready")).toBeTruthy();
    expect(await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: codex model`) })).toBeTruthy();
    expect(screen.queryByText(labels.chatPickBilling)).toBeNull();
  });
});

describe("main chat before dispatch", () => {
  const question = "내일 오후 회의 있어?";
  const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  const submit = () => fireEvent.keyDown(field(), { key: "Enter" });
  async function waiting(more: Partial<DesktopData> = {}) {
    const thread = chat(MAIN, "Arca", [say("hello", "Earlier reply")], { isMain: true });
    let reject!: () => void;
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(() =>
      new Promise((_, fail) => { reject = () => fail(new Error("disconnected")); }));
    const stopChatRun = vi.fn(async () => reject());
    const mount = () => open([thread], { sendChatMessage, stopChatRun, ...more });
    const window = mount();
    await screen.findByText("Earlier reply");
    fireEvent.input(field(), { target: { value: question } });
    submit();
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledOnce());
    expect(field().value).toBe("");
    const id = sendChatMessage.mock.calls[0]![6]!;
    expect(id).toBeTruthy();
    return { mount, window, thread, id, sendChatMessage, stopChatRun, reject };
  }

  it("recovers the first main message after storage refused its move to the new thread", async () => {
    const thread = chat(MAIN, "Arca", [], { isMain: true });
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(() => new Promise(() => {}));
    const first = open([], { createChatThread: async () => thread, claimMainChat: async () => ({ threadId: null }), sendChatMessage });
    await screen.findByRole("textbox", { name: labels.talkToArca });
    fireEvent.input(field(), { target: { value: question } });
    const original = Storage.prototype.setItem;
    const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key.startsWith("arca.sending.") && key.includes(MAIN)) throw new DOMException("full", "QuotaExceededError");
      original.call(this, key, value);
    });
    try {
      submit();
      await waitFor(() => expect(sendChatMessage).toHaveBeenCalledOnce());
      first.unmount();
    } finally { write.mockRestore(); }
    open([thread], { sendChatMessage });
    await waitFor(() => expect(field().value).toBe(question));
    submit();
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(2));
    expect(sendChatMessage.mock.calls[1]![6]).toBe(sendChatMessage.mock.calls[0]![6]);
  });

  it("still sends when the browser refuses draft writes", async () => {
    const thread = chat(MAIN, "Arca", [say("hello", "Earlier reply")], { isMain: true });
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(() => new Promise(() => {}));
    open([thread], { sendChatMessage });
    await screen.findByText("Earlier reply");
    fireEvent.input(field(), { target: { value: "Thanks" } });
    const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new DOMException("full", "QuotaExceededError"); });
    try {
      submit();
      await waitFor(() => expect(sendChatMessage).toHaveBeenCalledOnce());
      expect(field().value).toBe("");
    } finally { write.mockRestore(); }
  });

  it("waits for a settled snapshot before recovering a missing draft", async () => {
    const { window, mount, thread } = await waiting();
    window.unmount();
    thread.sendPending = true;
    mount();
    await screen.findByText("Earlier reply");
    expect(field().value).toBe("");
    thread.sendPending = false;
    await waitFor(() => expect(field().value).toBe(question), { timeout: 3500 });
  });

  it("a lost acknowledgement and a pending snapshot cannot restore a message still being stored", async () => {
    let pending = false;
    let confirm!: (thread: ChatThread) => void;
    const snapshot = chat(MAIN, "Arca", [say("hello", "Earlier reply")], { isMain: true });
    const readChatThread = vi.fn<DesktopData["readChatThread"]>(async () => {
      if (!pending) return structuredClone(snapshot);
      if (snapshot.sendPending) return new Promise<ChatThread>(resolve => { confirm = resolve; });
      snapshot.sendPending = true;
      return structuredClone(snapshot);
    });
    const { id, reject } = await waiting({ readChatThread });
    pending = true;
    reject();
    await waitFor(() => expect(confirm).toBeDefined());
    expect(field().value).toBe("");
    pending = false;
    snapshot.sendPending = false;
    snapshot.messages.push(say(id, question, { role: "user" }));
    await act(async () => { confirm(snapshot); });
    expect(field().value).toBe("");
  });

  it("Stop restores only the last follow-up still waiting for the first acknowledgement", async () => {
    const sendFollowUp = vi.fn(async () => {});
    const { stopChatRun, sendChatMessage } = await waiting({ sendFollowUp });
    fireEvent.input(field(), { target: { value: "And Friday?" } });
    submit();
    await waitFor(() => expect(field().value).toBe(""));
    fireEvent.click(await screen.findByRole("button", { name: labels.chatStopTask }));
    await waitFor(() => expect(field().value).toBe("And Friday?"));
    await act(async () => { sendChatMessage.mock.calls[0]![5]?.(); });
    expect(stopChatRun).not.toHaveBeenCalled();
    expect(sendFollowUp).not.toHaveBeenCalled();
  });

  it("keeps a waiting follow-up on reload when only the first message was stored", async () => {
    const { window, mount, id, thread } = await waiting({ sendFollowUp: async () => {} });
    fireEvent.input(field(), { target: { value: "And Friday?" } });
    submit();
    await waitFor(() => expect(field().value).toBe(""));
    window.unmount();
    thread.messages.push(say(id, question, { role: "user" }));
    mount();
    await screen.findByText(question);
    await waitFor(() => expect(field().value).toBe("And Friday?"));
  });

  it("Stop during a resumed read restores the original question instead of the connection notice", async () => {
    const card = "acace001-1234-5678-1234-123456789abc";
    const thread = chat(MAIN, "Arca", [say("q", question, { role: "user" }), say("a", "Please connect.", { connectKey: card })], { isMain: true });
    let cancel!: () => void;
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(() => new Promise((_, reject) => { cancel = () => reject(new Error("cancelled")); }));
    open([thread], {
      sendChatMessage, stopChatRun: async () => cancel(),
      connections: async action => action === "connect" ? { state: "on", choice: { id: "one", name: "test@example.com", generation: "new" } } : { state: "unchecked" },
    });
    const button = await screen.findByRole("button", { name: "Connect Google Calendar" });
    await waitFor(() => expect(button.hasAttribute("disabled")).toBe(false));
    fireEvent.click(button);
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledOnce());
    expect(sendChatMessage.mock.calls[0]![6]).toBe(card);
    fireEvent.click(await screen.findByRole("button", { name: labels.chatStopTask }));
    await waitFor(() => expect(field().value).toBe(question));
  });

  it("app quit before storage recovers a draft and retries with the original id", async () => {
    const { window, mount, id, sendChatMessage } = await waiting();
    window.unmount();
    mount();
    await waitFor(() => expect(field().value).toBe(question));
    expect(sendChatMessage).toHaveBeenCalledOnce();
    submit();
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(2));
    expect(sendChatMessage.mock.calls[1]![6]).toBe(id);
  });

  it("renderer reload after storage but before acknowledgement shows just the saved message", async () => {
    const { window, mount, id, thread, sendChatMessage } = await waiting();
    window.unmount();
    thread.messages.push(say(id, question, { role: "user" }));
    mount();
    await screen.findByText(question);
    expect(field().value).toBe("");
    expect(sendChatMessage).toHaveBeenCalledOnce();
  });

  it("daemon stop before storage restores the composer and keeps the draft on restart", async () => {
    const { window, mount, reject, sendChatMessage, id } = await waiting();
    reject();
    await waitFor(() => expect(field().value).toBe(question));
    window.unmount();
    mount();
    await screen.findByText("Earlier reply");
    await waitFor(() => expect(field().value).toBe(question));
    expect(sendChatMessage).toHaveBeenCalledOnce();
    submit();
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(2));
    expect(sendChatMessage.mock.calls[1]![6]).toBe(id);
  });

  it("Stop during classification puts the original text back without resending", async () => {
    const { stopChatRun, sendChatMessage } = await waiting();
    fireEvent.click(await screen.findByRole("button", { name: labels.chatStopTask }));
    await waitFor(() => expect(field().value).toBe(question));
    expect(stopChatRun).toHaveBeenCalledWith(MAIN);
    expect(sendChatMessage).toHaveBeenCalledOnce();
  });
});
