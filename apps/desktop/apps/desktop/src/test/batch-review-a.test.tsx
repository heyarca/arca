import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { Composer } from "../components/Composer";
import type { ComposerMenuSource } from "../components/ComposerMenu";
import { Chat } from "../screens/Chat";
import type { ChatMessage, ChatProvider, ChatThread, ComposerScope, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, startOnAgent } from "./fixtures";

// Fix-before-beta review findings (desktop batch review A, 12/01).
const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const png = (name: string) => new File([new Uint8Array(3)], name, { type: "image/png" });
const editor = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
const strip = () => screen.queryByRole("list", { name: labels.attachments });
const paste = (name: string) => fireEvent.paste(editor(), { clipboardData: { files: [png(name)], types: ["Files"] } });
const thread = (id: string, extra: Partial<ChatThread> = {}): ChatThread => ({ id, title: id, createdAt: at, updatedAt: at,
  messages: [{ id: `${id}-hello`, role: "assistant", markdown: `Hello from ${id}`, createdAt: at }], ...extra });

beforeEach(() => {
  startOnAgent();
  vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: (file: File) => "blob:" + file.name, revokeObjectURL: () => {} }));
});

describe("1 · the queued first message and the chip say which AI and how it is paid for", () => {
  const ai = (state: ChatProvider["state"], extra: Partial<ChatProvider> = {}): ChatProvider => ({
    id: "codex", driver: "codex", name: "ChatGPT", available: state === "ready", state,
    authStatus: state === "ready" ? "authenticated" : "unauthenticated",
    models: [{ id: "gpt", name: "GPT-6.2 Sol", isDefault: true, reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], defaultMode: "full-access", ...extra,
  });

  it("keeps the queued message until an explicitly selected usage-billed route is sent", async () => {
    let rows = [ai("signIn")];
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async () => { throw new Error("offline"); });
    render(<App data={fixtureData({ providerAction: async () => null, loginInTerminal: async () => {}, focusApp: async () => {}, sendChatMessage,
      createChatThread: async () => thread("t1", { messages: [] }), listChatProviders: async () => rows })} />);
    await screen.findByRole("region", { name: labels.firstRunTitle });
    fireEvent.change(editor(), { target: { value: "hello" } });
    fireEvent.keyDown(editor(), { key: "Enter" });
    fireEvent.click(await screen.findByRole("button", { name: labels.firstRunConnectChatGPT }));
    const card = () => within(screen.getByRole("group", { name: labels.queuedTitle }));
    expect(await card().findByText(labels.queuedViaName.replace("{name}", "ChatGPT"))).toBeTruthy();
    rows = [ai("ready", { subscription: false })];
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(await screen.findByText(labels.chatPickBilling)).toBeTruthy();
    expect(sendChatMessage).not.toHaveBeenCalled();
    expect(card().queryByRole("button", { name: labels.queuedSendNow })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`GPT-6.2 Sol.*${labels.modelBillingMeteredShort}`, "i") }));
    expect(await card().findByText(labels.queuedVia.replace("{name}", "ChatGPT").replace("{billing}", labels.modelBillingMetered))).toBeTruthy();
    expect(await screen.findByRole("button", { name: `${labels.modelPicker}: GPT-6.2 Sol · ChatGPT · ${labels.modelBillingMetered}` })).toBeTruthy();
    expect(sendChatMessage).not.toHaveBeenCalled();
    rows = [...rows, ai("ready", { id: "claude", driver: "claudeAgent", name: "Claude", subscription: true })];
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(sendChatMessage).not.toHaveBeenCalled();
    expect(card().getByText(labels.queuedVia.replace("{name}", "ChatGPT").replace("{billing}", labels.modelBillingMetered))).toBeTruthy();
    fireEvent.click(card().getByRole("button", { name: labels.queuedSendNow }));
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(1));
    expect(sendChatMessage.mock.calls[0]?.[3]).toMatchObject({ provider: "codex", model: "gpt", allowMetered: true });
  });

  it("does not call a sign-in unpaid or unknown while the engine is still looking, and asks again by itself", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      // The first answer after a start: signed in, and no word yet on how that is paid for.
      let row = ai("ready", { state: "checking" });
      render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [row] })} />);
      await screen.findByRole("button", { name: new RegExp(`^${labels.modelPicker}: GPT-6.2 Sol`) });
      expect(screen.queryByText(labels.modelBillingUnknownShort)).toBeNull();
      expect(screen.queryByText(labels.chatPickBilling)).toBeNull();
      expect(screen.queryByRole("region", { name: labels.firstRunTitle })).toBeNull();
      row = ai("ready", { subscription: true });
      await act(async () => { await vi.advanceTimersByTimeAsync(4100); });
      expect(screen.getByRole("button", { name: `${labels.modelPicker}: GPT-6.2 Sol · ChatGPT · ${labels.modelBillingSubscription}` })).toBeTruthy();
    } finally { vi.useRealTimers(); }
  });

  it("identifies a Claude custom endpoint as Gateway and explains possible usage charges", async () => {
    render(<App data={fixtureData({ listChatProviders: async () => [
      ai("ready", { id: "claude", driver: "claudeAgent", name: "Claude", customClaudeServer: true, subscription: false }),
    ] })} />);
    fireEvent.click(await screen.findByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` }));
    fireEvent.click(await screen.findByRole("button", { name: /GPT-6.2 Sol.*Gateway/i }));
    const picker = await screen.findByRole("button", { name: /Claude · Gateway/ });
    expect(picker.getAttribute("title")).toContain(labels.modelBillingUsageTooltip);
    fireEvent.click(picker);
    expect(within(screen.getByRole("listbox")).getByText("Gateway").getAttribute("title")).toBe(labels.modelBillingUsageTooltip);
  });

  it("says Subscription for a subscription sign-in", async () => {
    render(<App data={fixtureData({ listChatProviders: async () => [ai("ready", { subscription: true })] })} />);
    expect(await screen.findByRole("button", { name: `${labels.modelPicker}: GPT-6.2 Sol · ChatGPT · ${labels.modelBillingSubscription}` })).toBeTruthy();
  });

  it("no longer says the first run is subscription-only", () => {
    expect(catalogs.ko.firstRunDetail).toContain("이 Mac에서 이미 쓰는 AI로 대화해요");
    expect(catalogs.en.firstRunDetail).not.toMatch(/subscription/i);
    expect(catalogs.ko.modelBillingMetered).toBe("API 키/게이트웨이 (사용량 과금)");
    expect(catalogs.ko.modelBillingSubscription).toBe("구독");
  });
});

function twoThreads(overrides: Partial<DesktopData> = {}) {
  const store: Record<string, ChatThread> = { a: thread("a"), b: thread("b") };
  return fixtureData({ listChatThreads: async () => Object.values(store), readChatThread: async (id) => structuredClone(store[id]!),
    attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}`, ...overrides });
}
async function openThread(id: string) {
  fireEvent.click(await screen.findByRole("button", { name: id }));
  await screen.findByText(`Hello from ${id}`);
}

describe("2 · attachments stay with the thread they were added to", () => {
  it("does not carry files into another thread or a new chat, and keeps them for when you come back", async () => {
    render(<LanguageProvider><Chat data={twoThreads()} /></LanguageProvider>);
    await openThread("a");
    paste("for-a.png");
    expect(within(strip()!).getByRole("img", { name: "for-a.png" })).toBeTruthy();
    await openThread("b");
    expect(strip()).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: labels.newChat })[0]!);
    expect(strip()).toBeNull();
    await openThread("a");
    expect(within(strip()!).getByRole("img", { name: "for-a.png" })).toBeTruthy();
  });
});

describe("3 · text and files stay until the server takes the message", () => {
  it("keeps both when the upload fails, and the retry sends them", async () => {
    const calls: { text: string; files: string[]; messageId?: string }[] = [];
    const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _d, _s, _a, onDispatched, messageId, attachments) => {
      calls.push({ text, files: (attachments ?? []).map((a) => a.name), messageId });
      if (calls.length === 1) throw new Error("upload failed");
      onDispatched?.();
      return { id: "r", role: "assistant", markdown: "Got it", createdAt: at } satisfies ChatMessage;
    });
    render(<LanguageProvider><Chat data={twoThreads({ sendChatMessage })} /></LanguageProvider>);
    await openThread("a");
    paste("shot.png");
    fireEvent.input(editor(), { target: { value: "Look at this" } });
    fireEvent.keyDown(editor(), { key: "Enter" });
    expect((await screen.findByRole("alert")).textContent).toBe(labels.chatSendError);
    expect(editor().value).toBe("Look at this");
    expect(within(strip()!).getByRole("img", { name: "shot.png" })).toBeTruthy();
    fireEvent.keyDown(editor(), { key: "Enter" });
    await waitFor(() => expect(calls).toHaveLength(2));
    expect(calls[1]).toMatchObject({ text: "Look at this", files: ["shot.png"] });
    await waitFor(() => expect(editor().value).toBe(""));
    expect(strip()).toBeNull();
  });
});

describe("4–5 · follow-ups keep one id and steer only the run on screen", () => {
  const running = (activeRunId: string) => thread("a", { status: "running", activeRunId,
    messages: [{ id: "start", runId: activeRunId, role: "user", markdown: "Hello from a", createdAt: at }] });

  it("retries a failed follow-up with the id of its first submit and keeps the draft meanwhile", async () => {
    const ids: (string | undefined)[] = [];
    const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async (_id, _text, _mode, _sel, _files, messageId) => {
      ids.push(messageId);
      if (ids.length === 1) throw new Error("timed out");
    });
    const store = running("active");
    render(<LanguageProvider><Chat data={fixtureData({ sendFollowUp, listChatThreads: async () => [store], readChatThread: async () => structuredClone(store) })} /></LanguageProvider>);
    await openThread("a");
    fireEvent.input(editor(), { target: { value: "Then run tests" } });
    fireEvent.keyDown(editor(), { key: "Enter" });
    expect((await screen.findByRole("alert")).textContent).toBe(labels.queueSendError);
    expect(editor().value).toBe("Then run tests");
    fireEvent.keyDown(editor(), { key: "Enter" });
    await waitFor(() => expect(ids).toHaveLength(2));
    expect(ids[0]).toMatch(/^[0-9a-f-]{36}$/);
    expect(ids[1]).toBe(ids[0]);
  });

  it("treats an unclear follow-up the server stored as sent, without posting it again", async () => {
    const store = running("active");
    const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async (_id, text, _mode, _sel, _files, messageId) => {
      store.messages.push({ id: messageId!, runId: "later", role: "user", markdown: text, createdAt: at, delivery: "queued" });
      throw new Error("connection reset");
    });
    render(<LanguageProvider><Chat data={fixtureData({ sendFollowUp, listChatThreads: async () => [store], readChatThread: async () => structuredClone(store) })} /></LanguageProvider>);
    await openThread("a");
    fireEvent.input(editor(), { target: { value: "Then run tests" } });
    fireEvent.keyDown(editor(), { key: "Enter" });
    await waitFor(() => expect(editor().value).toBe(""));
    expect(screen.queryByText(labels.queueSendError)).toBeNull();
    expect(sendFollowUp).toHaveBeenCalledTimes(1);
  });

  it("keeps the intended run id when plain Enter races the next run", async () => {
    let store = running("active");
    const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async () => {});
    render(<LanguageProvider><Chat data={fixtureData({ sendFollowUp, listChatThreads: async () => [store], readChatThread: async () => structuredClone(store) })} /></LanguageProvider>);
    await openThread("a");
    store = running("next");
    fireEvent.input(editor(), { target: { value: "Focus on tests" } });
    fireEvent.keyDown(editor(), { key: "Enter" });
    await waitFor(() => expect(sendFollowUp).toHaveBeenCalledTimes(1));
    expect(sendFollowUp.mock.calls[0]?.[2]).toEqual({ type: "steer_active", targetRunId: "active" });
    expect(editor().value).toBe("");
  });
});

describe("6 · archive says how many runs it stops", () => {
  it("asks before archiving a thread with active or queued runs", async () => {
    const store = thread("a", { status: "running", activeRunId: "r1", messages: [
      { id: "m1", runId: "r1", role: "user", markdown: "Hello from a", createdAt: at },
      { id: "m2", runId: "r2", role: "user", markdown: "next", createdAt: at, delivery: "queued" }] });
    const manageChatThread = vi.fn<NonNullable<DesktopData["manageChatThread"]>>(async () => {});
    render(<LanguageProvider><Chat data={fixtureData({ manageChatThread, listChatThreads: async () => [store], readChatThread: async () => structuredClone(store) })} /></LanguageProvider>);
    fireEvent.contextMenu(await screen.findByRole("button", { name: "a" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadArchive }));
    const ask = await screen.findByRole("alertdialog", { name: labels.threadArchive });
    expect(ask.textContent).toContain(labels.threadArchiveConfirm.replace("{title}", "a").replace("{count}", "2"));
    expect(manageChatThread).not.toHaveBeenCalled();
    fireEvent.click(within(ask).getByRole("button", { name: labels.threadArchiveAnyway }));
    await waitFor(() => expect(manageChatThread).toHaveBeenCalledWith("a", { action: "archive" }));
  });
});

describe("7 · @ results and picked files belong to one workspace", () => {
  it("hides project A's matches and chips in project B and sends no A file link from B", async () => {
    let resolveB: (v: { entries: { path: string; kind: "file" }[]; truncated: boolean }) => void = () => {};
    const composerFiles = vi.fn(async (scope: ComposerScope) => scope.projectId === "a"
      ? { entries: [{ path: "src/alpha.ts", kind: "file" as const }], truncated: false }
      : new Promise<{ entries: { path: string; kind: "file" }[]; truncated: boolean }>((resolve) => { resolveB = resolve; }));
    const menu = (projectId: string): ComposerMenuSource => ({ data: { composerFiles }, scope: { projectId } });
    const send = vi.fn();
    const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
    const type = (value: string) => { field().value = value; field().setSelectionRange(value.length, value.length); fireEvent.input(field()); };
    const view = render(<Composer onSend={send} menu={menu("a")} />);
    type("fix @src");
    const option = await screen.findByRole("option");
    expect(option.textContent).toContain("alpha.ts");
    fireEvent.click(option);
    expect(screen.getByRole("list", { name: labels.mentionFiles })).toBeTruthy();
    type("fix @src");
    await screen.findByRole("option");
    view.rerender(<Composer onSend={send} menu={menu("b")} />);
    type("fix @src");
    await waitFor(() => expect(composerFiles).toHaveBeenLastCalledWith({ projectId: "b" }, "src", expect.any(AbortSignal)));
    expect(screen.queryByRole("option")).toBeNull();
    expect(screen.queryByRole("list", { name: labels.mentionFiles })).toBeNull();
    resolveB({ entries: [], truncated: false });
    // Typed by hand in B, the A pick is not turned into A's file link.
    type("fix @src/alpha.ts now");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledWith("fix @src/alpha.ts now");
  });
});

