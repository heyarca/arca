import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FirstRunConnect, useAiStatus } from "../components/FirstRunConnect";
import { ProviderSetup } from "../components/ProviderSetup";
import type { ChatProvider, DesktopData, ProviderLoginState } from "../data/contract";
import { classifyProviderError, friendlyProviderError, useProviderLogin } from "../data/providerLogin";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const ko = catalogs.ko;
const en = catalogs.en;
const RAW_401 = "Codex app-server provider probe failed: failed to load workspace requirements: cloud config: authentication failed (HTTP 401).";

const provider = (driver: string, state: ChatProvider["state"], extra: Partial<ChatProvider> = {}): ChatProvider => ({
  id: driver, driver, name: driver === "codex" ? "Codex" : driver === "claudeAgent" ? "Claude" : driver, available: state === "ready",
  state, authStatus: state === "ready" ? "authenticated" : state === "signIn" ? "unauthenticated" : "unknown",
  models: state === "ready" ? [{ id: `${driver}-m`, name: "m", reasoningLevels: [], speedTiers: [] }] : [], accessModes: ["full-access"], defaultMode: "full-access", ...extra,
});

describe("error mapping", () => {
  it.each([
    [RAW_401, "expired"],
    ["refresh token was revoked. Please log out and sign in again.", "expired"],
    ["Claude is not logged in", "expired"],
    ["Codex CLI is not authenticated. Run `codex login` and try again.", "signedOut"],
    ["spawn codex ENOENT", "notInstalled"],
    ["codex: command not found", "notInstalled"],
    ["429 Too Many Requests", "limit"],
    ["getaddrinfo ENOTFOUND api.openai.com", "network"],
    ["something unexpected happened", "other"],
  ] as const)("%s → %s", (raw, kind) => expect(classifyProviderError(raw)).toBe(kind));
  it("returns nothing for an empty message and keeps the raw text for Details", () => {
    expect(friendlyProviderError("  ")).toBeNull();
    expect(friendlyProviderError(undefined)).toBeNull();
    expect(friendlyProviderError("Claude Code is not authenticated. Run `claude auth login` and try again.")).toBeNull();
    expect(friendlyProviderError(RAW_401)).toMatchObject({ kind: "expired", key: "errProviderExpired", raw: RAW_401 });
  });
  it("has a ko and en line for every kind", () => {
    for (const key of ["errProviderExpired", "errProviderNotInstalled", "errProviderLimit", "errProviderNetwork", "errProviderOther"] as const) {
      expect(ko[key]).toContain("{name}");
      expect(en[key]).toContain("{name}");
    }
  });
});

/** A fake main-process sign-in whose state the test moves by hand. */
function fakeLogin() {
  let current: ProviderLoginState | null = null;
  const api = {
    start: vi.fn(async (driver: string) => (current = { id: 1, driver, phase: "starting" } as ProviderLoginState)),
    state: vi.fn(async () => current),
    cancel: vi.fn(async () => { if (current) current = { ...current, phase: "cancelled" }; }),
    submitCode: vi.fn(async (code: string) => code.length > 5),
  };
  return { api, set: (next: Partial<ProviderLoginState> | null) => { current = next ? { ...(current ?? { id: 1, driver: "codex" }), ...next } as ProviderLoginState : null; } };
}

describe("useProviderLogin", () => {
  afterEach(() => { vi.useRealTimers(); });
  it("polls while active and reports each ending exactly once", async () => {
    const { api, set } = fakeLogin();
    const finished = vi.fn();
    const { result } = renderHook(() => useProviderLogin(fixtureData({ providerLogin: api }), finished));
    await act(async () => { await result.current.start("codex"); });
    expect(result.current.state?.phase).toBe("starting");
    set({ phase: "waiting", code: "ABCD-12345" });
    await waitFor(() => expect(result.current.state).toMatchObject({ phase: "waiting", code: "ABCD-12345" }), { timeout: 3000 });
    set({ phase: "succeeded" });
    await waitFor(() => expect(result.current.state?.phase).toBe("succeeded"), { timeout: 3000 });
    expect(finished).toHaveBeenCalledTimes(1);
    expect(finished).toHaveBeenCalledWith(expect.objectContaining({ phase: "succeeded" }));
  });
  it("a start that throws ends as failed, never as a silent wait", async () => {
    const { api } = fakeLogin();
    api.start.mockRejectedValueOnce(new Error("ipc"));
    const { result } = renderHook(() => useProviderLogin(fixtureData({ providerLogin: api })));
    await act(async () => { await result.current.start("codex"); });
    expect(result.current.state).toMatchObject({ phase: "failed" });
  });
  it("a sign-in the main process forgot becomes cancelled", async () => {
    const { api, set } = fakeLogin();
    const { result } = renderHook(() => useProviderLogin(fixtureData({ providerLogin: api })));
    await act(async () => { await result.current.start("codex"); });
    set(null);
    await waitFor(() => expect(result.current.state?.phase).toBe("cancelled"), { timeout: 3000 });
  });
  it("picks up a sign-in that was already running after a reload", async () => {
    const { api, set } = fakeLogin();
    set({ id: 5, driver: "codex", phase: "waiting", code: "ABCD-12345" });
    const { result } = renderHook(() => useProviderLogin(fixtureData({ providerLogin: api })));
    await waitFor(() => expect(result.current.state).toMatchObject({ id: 5, phase: "waiting" }));
  });
});

function firstRun(data: DesktopData, onConnect = vi.fn()) {
  function Host() {
    const ai = useAiStatus(data);
    return <FirstRunConnect data={data} ai={ai} onConnect={onConnect} />;
  }
  render(<LanguageProvider><Host /></LanguageProvider>);
  return onConnect;
}

describe("first run: sign in inside Arca", () => {
  afterEach(() => { localStorage.clear(); });
  it("shows the Codex code big with Copy and Open browser, then lands when the engine sees the account", async () => {
    localStorage.setItem("appLanguage", "ko");
    const { api, set } = fakeLogin();
    let rows = [provider("codex", "signIn"), provider("claudeAgent", "signIn")];
    const openMarkdownLink = vi.fn(async () => {});
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const onConnect = firstRun(fixtureData({ providerLogin: api, providerAction: async () => null, openMarkdownLink, listChatProviders: async () => rows }));
    fireEvent.click(await screen.findByRole("button", { name: ko.firstRunConnectChatGPT }));
    expect(api.start).toHaveBeenCalledWith("codex");
    expect(onConnect).toHaveBeenCalledWith({ driver: "codex", provider: "codex" });
    await screen.findByText(ko.loginStarting.replace("{name}", "ChatGPT"));
    set({ phase: "waiting", code: "CVTG-PJH02", url: "https://auth.openai.com/codex/device" });
    const code = await screen.findByLabelText(ko.loginCode, undefined, { timeout: 3000 });
    expect(code.textContent).toBe("CVTG-PJH02");
    fireEvent.click(screen.getByRole("button", { name: ko.loginCopyCode }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("CVTG-PJH02"));
    fireEvent.click(screen.getByRole("button", { name: ko.loginOpenBrowser }));
    expect(openMarkdownLink).toHaveBeenCalledWith("https://auth.openai.com/codex/device");
    set({ phase: "succeeded" });
    rows = [provider("codex", "ready"), provider("claudeAgent", "signIn")];
    // The engine sees the account: the card gets out of the way and the chat takes over, nothing cancelled.
    await waitFor(() => expect(screen.queryByRole("region", { name: ko.firstRunTitle })).toBeNull(), { timeout: 8000 });
    expect(onConnect).not.toHaveBeenCalledWith(null);
  }, 20000);

  it.each([
    ["cancelled", "loginCancelled", "loginRetryCancelled"],
    ["timedOut", "loginTimedOut", "loginRetry"],
    ["failed", "loginFailed", "loginRetry"],
  ] as const)("%s says so and offers a way forward", async (phase, line, button) => {
    const { api, set } = fakeLogin();
    const onConnect = firstRun(fixtureData({ providerLogin: api, providerAction: async () => null, listChatProviders: async () => [provider("codex", "signIn"), provider("claudeAgent", "signIn")] }));
    fireEvent.click(await screen.findByRole("button", { name: en.firstRunConnectChatGPT }));
    set({ phase, reason: phase === "failed" ? "exited" : undefined, detail: phase === "failed" ? "exit 1" : undefined });
    await screen.findByText(en[line].replace("{name}", "ChatGPT"), undefined, { timeout: 3000 });
    // It is called in an effect, after the text is there.
    await waitFor(() => expect(onConnect).toHaveBeenLastCalledWith(null));
    if (phase === "failed") expect(screen.getByText("exit 1")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: en[button] }));
    await waitFor(() => expect(api.start).toHaveBeenCalledTimes(2));
  });

  it("Cancel stops the CLI and shows the cancelled state", async () => {
    const { api, set } = fakeLogin();
    firstRun(fixtureData({ providerLogin: api, providerAction: async () => null, listChatProviders: async () => [provider("codex", "signIn"), provider("claudeAgent", "signIn")] }));
    fireEvent.click(await screen.findByRole("button", { name: en.firstRunConnectChatGPT }));
    set({ phase: "waiting", code: "ABCD-12345" });
    fireEvent.click(await screen.findByRole("button", { name: en.cancel }, { timeout: 3000 }));
    expect(api.cancel).toHaveBeenCalled();
    await screen.findByText(en.loginCancelled);
  });

  it("after Cancel and Close nothing keeps waiting", async () => {
    const { api, set } = fakeLogin();
    firstRun(fixtureData({ providerLogin: api, providerAction: async () => null, listChatProviders: async () => [provider("codex", "signIn"), provider("claudeAgent", "signIn")] }));
    fireEvent.click(await screen.findByRole("button", { name: en.firstRunConnectClaude }));
    set({ driver: "claudeAgent", phase: "waiting", url: "https://claude.com/x", acceptsCode: true });
    fireEvent.click(await screen.findByRole("button", { name: en.cancel }, { timeout: 3000 }));
    fireEvent.click(await screen.findByRole("button", { name: en.loginClose }));
    expect(screen.queryByText(en.firstRunWaiting.replace("{name}", "Claude"))).toBeNull();
    expect(screen.queryByText(en.firstRunWaiting.replace("{name}", en.firstRunClaude))).toBeNull();
    expect(screen.getByRole("button", { name: en.firstRunConnectClaude })).toBeTruthy();
  });

  it("Claude: paste the code back, with a plain error when it is refused", async () => {
    const { api, set } = fakeLogin();
    firstRun(fixtureData({ providerLogin: api, providerAction: async () => null, listChatProviders: async () => [provider("codex", "signIn"), provider("claudeAgent", "signIn")] }));
    fireEvent.click(await screen.findByRole("button", { name: en.firstRunConnectClaude }));
    set({ driver: "claudeAgent", phase: "waiting", url: "https://claude.com/cai/oauth/authorize?x=1", acceptsCode: true });
    const input = await screen.findByLabelText(en.loginPasteLabel, undefined, { timeout: 3000 });
    fireEvent.change(input, { target: { value: "bad" } });
    fireEvent.click(screen.getByRole("button", { name: en.loginPasteSubmit }));
    await screen.findByText(en.loginPasteRejected);
    fireEvent.change(input, { target: { value: "AbC123-xyz_456" } });
    fireEvent.click(screen.getByRole("button", { name: en.loginPasteSubmit }));
    await waitFor(() => expect(api.submitCode).toHaveBeenLastCalledWith("AbC123-xyz_456"));
  });

  it("an expired Codex login says so in plain words with a re-login button, raw text only under Details", async () => {
    const { api } = fakeLogin();
    firstRun(fixtureData({ providerLogin: api, providerAction: async () => null,
      listChatProviders: async () => [provider("codex", "attention", { message: RAW_401, authStatus: "unknown" }), provider("claudeAgent", "signIn")] }));
    const button = await screen.findByRole("button", { name: ko.loginRelogin.replace("{name}", ko.firstRunChatGPT) }).catch(() => null)
      ?? await screen.findByRole("button", { name: en.loginRelogin.replace("{name}", en.firstRunChatGPT) });
    expect(button).toBeTruthy();
    expect(screen.getAllByText(/expired|만료/).length).toBeGreaterThan(0);
    expect(screen.queryByText(RAW_401)).toBeNull();
    fireEvent.click(button);
    expect(api.start).toHaveBeenCalledWith("codex");
  });

  it("a host without in-app sign-in keeps the Terminal path", async () => {
    const loginInTerminal = vi.fn(async () => {});
    firstRun(fixtureData({ loginInTerminal, providerAction: async () => null, listChatProviders: async () => [provider("codex", "signIn"), provider("claudeAgent", "signIn")] }));
    fireEvent.click(await screen.findByRole("button", { name: en.firstRunConnectChatGPT }));
    await waitFor(() => expect(loginInTerminal).toHaveBeenCalledWith("codex"));
  });
});

describe("Settings → AI: signed-in providers first, the rest folded", () => {
  it("lists connected providers and puts the off ones under 'Add another AI'", async () => {
    localStorage.setItem("appLanguage", "ko");
    try {
      const rows = [provider("codex", "ready"), provider("claudeAgent", "signIn"), ...["cursor", "grok", "opencode", "kiro", "fx", "muse", "pi", "antigravity"].map(d => provider(d, "disabled"))];
      render(<LanguageProvider><ProviderSetup data={fixtureData({ providerAction: async () => null, providerLogin: fakeLogin().api, listChatProviders: async () => rows })} /></LanguageProvider>);
      await screen.findByText("Codex");
      const lists = screen.getAllByRole("list");
      // Signed-in Codex, plus Claude waiting for its sign-in: both stay in view.
      expect(within(lists[0]!).getAllByRole("listitem")).toHaveLength(2);
      const more = screen.getByText(ko.aiAddOther).closest("details")!;
      expect(more.open).toBe(false);
      expect(within(more).getAllByRole("listitem")).toHaveLength(8);
    } finally { localStorage.removeItem("appLanguage"); }
  });

  it("keeps an expired provider in the main list with 'Sign in again' and a plain message", async () => {
    localStorage.setItem("appLanguage", "ko");
    try {
      const rows = [provider("codex", "attention", { message: RAW_401 }), provider("cursor", "disabled")];
      const { api } = fakeLogin();
      render(<LanguageProvider><ProviderSetup data={fixtureData({ providerAction: async () => null, providerLogin: api, listChatProviders: async () => rows })} /></LanguageProvider>);
      const relogin = await screen.findByRole("button", { name: ko.aiRelogin });
      expect(screen.getByText(ko.errProviderExpired.replace("{name}", "Codex"))).toBeTruthy();
      expect(screen.queryByText(RAW_401)).toBeNull();
      fireEvent.click(relogin);
      await waitFor(() => expect(api.start).toHaveBeenCalledWith("codex"));
    } finally { localStorage.removeItem("appLanguage"); }
  });
});
