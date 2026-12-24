import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ChangedFiles } from "../components/ChangedFiles";
import { SIGN_IN_WAIT_MS, useAiStatus } from "../components/FirstRunConnect";
import type { ChatMessage, ChatProvider, ChatSelection, ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, startOnAgent } from "./fixtures";
import { newChatInProject } from "./sidebar";

// The fix-before-beta findings on the first chat in 60 seconds (PR #149 review).
const labels = catalogs.en;
const at = "2026-12-01T09:00:00Z";
const ai = (driver: string, state: ChatProvider["state"], extra: Partial<ChatProvider> = {}): ChatProvider => ({
  id: driver, driver, name: driver, available: state === "ready", state,
  authStatus: state === "ready" ? "authenticated" : state === "signIn" ? "unauthenticated" : "unknown",
  models: [{ id: `${driver}-m`, name: `${driver} model`, reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], defaultMode: "full-access", ...extra,
});
type Send = (id: string, text: string, onDelta: (d: string) => void, selection?: ChatSelection, onActivity?: unknown, onDispatched?: () => void, messageId?: string) => Promise<ChatMessage>;
const reply = (): Send => vi.fn<Send>(async (_id, _text, _delta, _sel, _act, onDispatched) => { onDispatched?.(); return { id: "r", role: "assistant", markdown: "Hi", createdAt: at }; });
const composer = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
function type(text: string) {
  fireEvent.change(composer(), { target: { value: text } });
  fireEvent.keyDown(composer(), { key: "Enter" });
}
const card = () => within(screen.getByRole("group", { name: labels.queuedTitle }));
const QUEUE = "arcaQueuedMessage:local";

beforeEach(startOnAgent);
afterEach(() => { vi.useRealTimers(); });

describe("first message before an AI is connected", () => {
  it("goes out on the provider the user clicked, not the picker's saved choice", async () => {
    // The picker remembers Claude; the user connects ChatGPT; both turn ready together.
    localStorage.setItem("arcaThreadModel:new", JSON.stringify({ provider: "claudeAgent", model: "claudeAgent-m" }));
    let rows = [ai("codex", "signIn"), ai("claudeAgent", "signIn")];
    const sendChatMessage = reply();
    const createChatThread = vi.fn<(s?: ChatSelection) => Promise<ChatThread>>(async () => ({ id: "t1", title: "", createdAt: at, updatedAt: at, messages: [] }) as ChatThread);
    render(<App data={fixtureData({ providerAction: async () => null, loginInTerminal: async () => {}, focusApp: async () => {}, sendChatMessage, createChatThread, listChatProviders: async () => rows })} />);
    await screen.findByRole("region", { name: labels.firstRunTitle });
    type("hello");
    fireEvent.click(await screen.findByRole("button", { name: labels.firstRunConnectChatGPT }));
    await screen.findByText(labels.firstRunWaiting.replace("{name}", labels.firstRunChatGPT));
    rows = [ai("codex", "ready"), ai("claudeAgent", "ready")];
    await act(async () => window.dispatchEvent(new Event("focus")));
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalled());
    expect(createChatThread.mock.calls[0]![0]).toMatchObject({ provider: "codex" });
    expect(vi.mocked(sendChatMessage).mock.calls[0]![3]).toMatchObject({ provider: "codex", model: "codex-m" });
  });

  it("prefers a subscription for a suggestion when both are signed in", async () => {
    const sendChatMessage = reply();
    const createChatThread = vi.fn<(s?: ChatSelection) => Promise<ChatThread>>(async () => ({ id: "t1", title: "", createdAt: at, updatedAt: at, messages: [] }) as ChatThread);
    render(<App data={fixtureData({ providerAction: async () => null, sendChatMessage, createChatThread,
      listChatProviders: async () => [ai("api", "ready", { subscription: false }), ai("codex", "ready", { subscription: true })] })} />);
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    await waitFor(() => expect(chip.disabled).toBe(false));
    fireEvent.click(chip);
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalled());
    expect(createChatThread.mock.calls[0]![0]).toMatchObject({ provider: "codex" });
    expect(vi.mocked(sendChatMessage).mock.calls[0]![3]).toMatchObject({ provider: "codex" });
  });

  it("keeps the first message waiting until a metered route is selected", async () => {
    const sendChatMessage = reply();
    render(<App data={fixtureData({ providerAction: async () => null, sendChatMessage,
      listChatProviders: async () => [ai("codex", "ready", { subscription: false })] })} />);
    await screen.findByText(labels.chatPickBilling);
    type("waiting for a route");
    expect(await card().findByText("waiting for a route")).toBeTruthy();
    expect(sendChatMessage).not.toHaveBeenCalled();
  });

  it("requires an explicit model selection before using a usage-billed provider", async () => {
    const sendChatMessage = reply();
    render(<App data={fixtureData({ providerAction: async () => null, sendChatMessage,
      listChatProviders: async () => [ai("codex", "ready", { subscription: false })] })} />);
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    expect(chip.disabled).toBe(true);
    fireEvent.click(chip);
    expect(sendChatMessage).not.toHaveBeenCalled();
    expect(await screen.findByText(labels.chatPickBilling)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`codex model.*${labels.modelBillingMeteredShort}`, "i") }));
    await screen.findByText(labels.modelBillingMeteredShort);
    type("send this");
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(1));
    const selected = { provider: "codex", model: "codex-m", allowMetered: true };
    expect(vi.mocked(sendChatMessage).mock.calls[0]![3]).toMatchObject(selected);
    await waitFor(() => expect(composer().value).toBe(""));
    await screen.findByText(labels.modelBillingMeteredShort);
    type("send a follow-up");
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalledTimes(2));
    expect(vi.mocked(sendChatMessage).mock.calls[1]![3]).toMatchObject(selected);
  });

  it("goes out only in the project it was typed in, never in the folder open when the AI connects", async () => {
    let rows = [ai("codex", "signIn")];
    const createChatThread = vi.fn<(s?: ChatSelection) => Promise<ChatThread>>(async () => ({ id: "t1", title: "", createdAt: at, updatedAt: at, messages: [] }) as ChatThread);
    render(<App data={fixtureData({ providerAction: async () => null, sendChatMessage: reply(), createChatThread, listChatProviders: async () => rows,
      listProjects: async () => [{ id: "a", title: "Alpha", workspaceRoot: "/a" }, { id: "b", title: "Beta", workspaceRoot: "/b" }, { id: "c", title: "Gamma", workspaceRoot: "/c" }] })} />);
    await newChatInProject("Alpha");
    await screen.findByRole("region", { name: labels.firstRunTitle });
    type("fix alpha");
    expect(await card().findByText("fix alpha")).toBeTruthy();
    await newChatInProject("Beta");
    expect(screen.queryByRole("group", { name: labels.queuedTitle })).toBeNull();
    type("fix beta");
    expect(await card().findByText("fix beta")).toBeTruthy();
    await newChatInProject("Alpha");
    expect(await card().findByText("fix alpha")).toBeTruthy();
    await newChatInProject("Gamma");
    expect(screen.queryByRole("group", { name: labels.queuedTitle })).toBeNull();
    rows = [ai("codex", "ready")];
    await act(async () => window.dispatchEvent(new Event("focus")));
    await screen.findByRole("button", { name: labels.firstChipPlan });
    await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
    expect(createChatThread).not.toHaveBeenCalled();
    await newChatInProject("Alpha");
    await waitFor(() => expect(createChatThread).toHaveBeenCalledTimes(1));
    expect(createChatThread.mock.calls[0]![0]).toMatchObject({ projectId: "a", title: "fix alpha" });
  });

  it("survives a reload and a failed thread create, and retries under the same message id", async () => {
    const data = (create: DesktopData["createChatThread"], send: Send, rows: ChatProvider[]) =>
      fixtureData({ providerAction: async () => null, createChatThread: create, sendChatMessage: send, listChatProviders: async () => rows });
    const first = render(<App data={data(async () => { throw new Error("no"); }, reply(), [ai("codex", "signIn")])} />);
    await screen.findByRole("region", { name: labels.firstRunTitle });
    type("remember me");
    await card().findByText("remember me");
    const stored = JSON.parse(localStorage.getItem(QUEUE)!) as { id: string };
    first.unmount();
    // Reopened: still waiting. The AI is ready but the first create fails.
    let fail = true;
    const sendChatMessage = reply();
    const createChatThread = vi.fn(async () => { if (fail) throw new Error("engine down"); return { id: "t1", title: "", createdAt: at, updatedAt: at, messages: [] } as ChatThread; });
    render(<App data={data(createChatThread, sendChatMessage, [ai("codex", "ready")])} />);
    expect(await card().findByText(labels.queuedFailed)).toBeTruthy();
    expect(card().getByText("remember me")).toBeTruthy();
    expect(localStorage.getItem(QUEUE)).not.toBeNull();
    fail = false;
    fireEvent.click(card().getByRole("button", { name: labels.tryAgain }));
    await waitFor(() => expect(sendChatMessage).toHaveBeenCalled());
    expect(vi.mocked(sendChatMessage).mock.calls[0]![6]).toBe(stored.id);
    await waitFor(() => expect(localStorage.getItem(QUEUE)).toBeNull());
  });

  it("can be edited or cancelled, and a second message asks before replacing it", async () => {
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "signIn")] })} />);
    await screen.findByRole("region", { name: labels.firstRunTitle });
    type("one");
    await card().findByText("one");
    type("two");
    expect(await card().findByText(labels.queuedReplaceAsk)).toBeTruthy();
    fireEvent.click(card().getByRole("button", { name: labels.queuedKeep }));
    await card().findByText("one");
    expect(composer().value).toBe("two");
    fireEvent.keyDown(composer(), { key: "Enter" });
    fireEvent.click(await card().findByRole("button", { name: labels.queuedReplace }));
    await card().findByText("two");
    await waitFor(() => expect(composer().value).toBe(""));
    fireEvent.click(card().getByRole("button", { name: labels.queuedEdit }));
    await waitFor(() => expect(composer().value).toBe("two"));
    expect(screen.queryByRole("group", { name: labels.queuedTitle })).toBeNull();
    fireEvent.keyDown(composer(), { key: "Enter" });
    fireEvent.click(await card().findByRole("button", { name: labels.queuedCancel }));
    expect(screen.queryByRole("group", { name: labels.queuedTitle })).toBeNull();
    expect(localStorage.getItem(QUEUE)).toBeNull();
  });
});

describe("waiting for a sign-in", () => {
  const wrapper = ({ children }: { children: ReactNode }) => <LanguageProvider>{children}</LanguageProvider>;
  function hook(rows: () => ChatProvider[]) {
    const providerAction = vi.fn(async () => null);
    const focusApp = vi.fn(async () => {});
    const data = fixtureData({ providerAction, focusApp, listChatProviders: async () => rows() });
    const view = renderHook(() => useAiStatus(data), { wrapper });
    return { ...view, providerAction, focusApp };
  }
  const refreshes = (spy: ReturnType<typeof vi.fn>) => spy.mock.calls.filter((c) => c[1] === "refresh").length;

  it("re-checks one provider while visible, stops when hidden, on cancel and after the wait expires", async () => {
    vi.useFakeTimers();
    const { result, providerAction } = hook(() => [ai("codex", "signIn")]);
    await act(async () => { await vi.advanceTimersByTimeAsync(10); });
    act(() => result.current.startSignIn({ driver: "codex", provider: "codex", name: "firstRunChatGPT" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(8_100); });
    expect(refreshes(providerAction)).toBe(2);
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(refreshes(providerAction)).toBe(2);
    Object.defineProperty(document, "hidden", { configurable: true, value: false });
    document.dispatchEvent(new Event("visibilitychange"));
    await act(async () => { await vi.advanceTimersByTimeAsync(SIGN_IN_WAIT_MS); });
    expect(result.current.attempt).toBeNull();
    expect(result.current.expired).toBe("firstRunChatGPT");
    const atExpiry = refreshes(providerAction);
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(refreshes(providerAction)).toBe(atExpiry);
    act(() => result.current.startSignIn({ driver: "codex", provider: "codex", name: "firstRunChatGPT" }));
    act(() => result.current.cancelSignIn());
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(refreshes(providerAction)).toBe(atExpiry);
  });

  it("comes back to the front only for the provider being signed in, never after a cancel", async () => {
    let rows = [ai("codex", "signIn"), ai("claudeAgent", "signIn")];
    const { result, focusApp } = hook(() => rows);
    await waitFor(() => expect(result.current.ready).toBe(false));
    act(() => result.current.startSignIn({ driver: "codex", provider: "codex", name: "firstRunChatGPT" }));
    rows = [ai("codex", "signIn"), ai("claudeAgent", "ready")];
    await act(async () => window.dispatchEvent(new Event("arca:providers-changed")));
    await waitFor(() => expect(result.current.ready).toBe(true));
    expect(focusApp).not.toHaveBeenCalled();
    rows = [ai("codex", "ready"), ai("claudeAgent", "ready")];
    await act(async () => window.dispatchEvent(new Event("arca:providers-changed")));
    await waitFor(() => expect(focusApp).toHaveBeenCalledTimes(1));
    expect(result.current.attempt).toBeNull();
  });

  it("does not take focus when the sign-in was cancelled", async () => {
    let rows = [ai("codex", "signIn")];
    const { result, focusApp } = hook(() => rows);
    await waitFor(() => expect(result.current.ready).toBe(false));
    act(() => result.current.startSignIn({ driver: "codex", provider: "codex", name: "firstRunChatGPT" }));
    act(() => result.current.cancelSignIn());
    rows = [ai("codex", "ready")];
    await act(async () => window.dispatchEvent(new Event("arca:providers-changed")));
    await waitFor(() => expect(result.current.ready).toBe(true));
    expect(focusApp).not.toHaveBeenCalled();
  });
});

describe("per-provider first-run states", () => {
  it("keeps usable buttons when one provider is still checking, and says which", async () => {
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "checking"), ai("claudeAgent", "signIn")] })} />);
    const panel = within(await screen.findByRole("region", { name: labels.firstRunTitle }));
    expect(await panel.findByRole("button", { name: labels.firstRunConnectClaude })).toBeTruthy();
    expect(panel.getByRole("button", { name: labels.firstRunConnectChatGPT }).getAttribute("aria-describedby")).toBeTruthy();
    expect(panel.getByText(labels.firstRunRowChecking)).toBeTruthy();
  });

  it("offers retry and Settings when the provider list fails, and buttons when it is empty", async () => {
    let fail = true;
    const list = vi.fn(async () => { if (fail) throw new Error("engine down"); return []; });
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: list })} />);
    // Failing for longer than the engine's start-up grace is a real failure worth saying out loud.
    const panel = within(await screen.findByRole("region", { name: labels.firstRunTitle }));
    expect(await panel.findByText(labels.firstRunListError, { exact: false }, { timeout: 12_000 })).toBeTruthy();
    expect(panel.getByRole("button", { name: labels.firstRunOther })).toBeTruthy();
    expect(panel.getByRole("button", { name: labels.firstRunConnectChatGPT })).toBeTruthy();
    fail = false;
    fireEvent.click(panel.getByRole("button", { name: labels.tryAgain }));
    await waitFor(() => expect(panel.queryByText(labels.firstRunListError, { exact: false })).toBeNull());
    expect(panel.getByRole("button", { name: labels.firstRunConnectClaude })).toBeTruthy();
  }, 20_000);

  it("stays quiet while the engine is still starting, then connects by itself without the connect wall", async () => {
    let starting = true;
    const list = vi.fn(async () => { if (starting) throw new Error("engine starting"); return [ai("codex", "ready")]; });
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: list })} />);
    await waitFor(() => expect(list).toHaveBeenCalled());
    await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
    expect(screen.queryByText(labels.firstRunListError, { exact: false })).toBeNull();
    expect(screen.queryByRole("button", { name: labels.firstRunConnectChatGPT })).toBeNull();
    expect(screen.queryByRole("heading", { name: labels.firstRunTitle })).toBeNull();
    starting = false;
    await act(async () => window.dispatchEvent(new Event("focus")));
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    await waitFor(() => expect(chip.disabled).toBe(false));
    expect(screen.queryByRole("region", { name: labels.firstRunTitle })).toBeNull();
  });

  it("stays quiet at relaunch while a signed-in provider is still loading its models", async () => {
    let loaded = false;
    const list = vi.fn(async () => [ai("codex", "ready", { models: loaded ? ai("codex", "ready").models : [] }), ai("claudeAgent", "signIn")]);
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: list })} />);
    await waitFor(() => expect(list).toHaveBeenCalled());
    await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
    expect(screen.queryByRole("button", { name: labels.firstRunConnectChatGPT })).toBeNull();
    expect(screen.queryByRole("heading", { name: labels.firstRunTitle })).toBeNull();
    loaded = true;
    await act(async () => window.dispatchEvent(new Event("focus")));
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    await waitFor(() => expect(chip.disabled).toBe(false));
  });

  it("treats a signed-in provider with no models as not ready instead of disabling every suggestion", async () => {
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "ready", { models: [] }), ai("claudeAgent", "signIn")] })} />);
    expect(await screen.findByRole("region", { name: labels.firstRunTitle })).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.firstChipPlan })).toBeNull();
  });
});

describe("after the first reply", () => {
  it("says so when fixing in a folder fails, and stays quiet when the picker is cancelled", async () => {
    let fail = false;
    const data = { ...fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "ready")] }),
      listProjects: async () => [], addProject: async () => { if (fail) throw new Error("denied"); return null; } } as DesktopData;
    render(<App data={data} />);
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipFix });
    await waitFor(() => expect(chip.disabled).toBe(false));
    fireEvent.click(chip);
    await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
    expect(screen.queryByText(labels.fixFolderError, { exact: false })).toBeNull();
    fail = true;
    fireEvent.click(chip);
    const alert = await screen.findByText(labels.fixFolderError, { exact: false });
    expect(within(alert).getByRole("button", { name: labels.tryAgain })).toBeTruthy();
  });

  it("offers the iPhone only after a reply arrived, and keeps offering it in the thread", async () => {
    const replied: ChatThread = { id: "t1", title: "x", createdAt: at, updatedAt: at, messages: [
      { id: "u", role: "user", markdown: "hi", createdAt: at }, { id: "a", role: "assistant", markdown: "Hello", createdAt: at }] };
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [ai("codex", "ready")],
      createChatThread: async () => ({ ...replied, messages: [] }), readChatThread: async () => replied })} />);
    const chip = await screen.findByRole<HTMLButtonElement>("button", { name: labels.firstChipPlan });
    expect(screen.queryByRole("group", { name: labels.phoneOfferTitle })).toBeNull();
    await waitFor(() => expect(chip.disabled).toBe(false));
    fireEvent.click(chip);
    await screen.findByText("Hello");
    expect(await screen.findByRole("group", { name: labels.phoneOfferTitle })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: labels.phoneOfferLater }));
    expect(screen.queryByRole("group", { name: labels.phoneOfferTitle })).toBeNull();
  });
});

describe("changed files", () => {
  it("shows that changes could not be read instead of hiding the card", () => {
    const thread = { id: "t", title: "", createdAt: at, updatedAt: at, status: "idle", changes: [], missingChanges: true,
      messages: [{ id: "a", role: "assistant", markdown: "done", createdAt: at }] } as ChatThread;
    render(<LanguageProvider><ChangedFiles data={fixtureData()} thread={thread} folder="/work" /></LanguageProvider>);
    expect(screen.getByRole("region", { name: labels.changedFiles })).toBeTruthy();
    expect(screen.getByText(labels.changesUnreadable)).toBeTruthy();
  });

  it("shows nothing for a plain chat with no folder, even when a snapshot looks unread", () => {
    const thread = { id: "t", title: "", createdAt: at, updatedAt: at, status: "idle", changes: [], missingChanges: true,
      checkpointTurns: [{ runId: "r", ordinal: 1 }], messages: [{ id: "a", role: "assistant", markdown: "What time?", createdAt: at }] } as ChatThread;
    render(<LanguageProvider><ChangedFiles data={fixtureData({ threadDiff: async () => ({ diff: "", repositories: [] }), openInEditor: async () => {} })} thread={thread} folder={null} /></LanguageProvider>);
    expect(screen.queryByRole("region", { name: labels.changedFiles })).toBeNull();
    expect(screen.queryByText(labels.changesUnreadable)).toBeNull();
    expect(screen.queryByText(labels.viewDiff)).toBeNull();
  });

  it("still hides on a confirmed empty change list", () => {
    const thread = { id: "t", title: "", createdAt: at, updatedAt: at, changes: [], messages: [] } as ChatThread;
    render(<LanguageProvider><ChangedFiles data={fixtureData()} thread={thread} folder={null} /></LanguageProvider>);
    expect(screen.queryByRole("region", { name: labels.changedFiles })).toBeNull();
  });
});
