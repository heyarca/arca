import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { SecretCard } from "../components/SecretCard";
import { ShortcutsPage } from "../components/settings/ShortcutsPage";
import { StoragePage } from "../components/settings/StoragePage";
import { UsagePage } from "../components/settings/UsagePage";
import { LanguageProvider } from "../strings/language";
import type { AdminData, EngineSettings, ProjectSettings, ProviderInstance } from "../data/admin";
import type { LocalMeetings } from "../data/localMeetings";
import { formatBytes, formatCost, formatTokens, usageBy, usageTotals, usageWindow } from "../data/admin";
import type { ChatProvider, ChatThread } from "../data/contract";
import { chordFor, chordLabel, chordOf, conflictFor, resolveChoice, savable, setShortcuts } from "../data/shortcuts";
import { DEFAULT_TYPOGRAPHY, readTypography, terminalFont, TYPOGRAPHY_KEY } from "../design/typography";
import { catalogs } from "../strings/catalog";
import { dateAndTime } from "../strings/format";
import { fixtureData } from "./fixtures";
import { findSelectTrigger, pickOption, selectTrigger, selectValue } from "./select";

const en = catalogs.en;
const rules = { worktreeKeepWhen: "uncommitted-changes" as const, worktreeAfterDays: null, worktreeSettledAfterDays: null, worktreeOnMerge: false, worktreeOnDelete: false, worktreeUnchanged: false, browserArtifactsAfterDays: null, logsAfterDays: null };
const engine = (over: Partial<EngineSettings> = {}): EngineSettings => ({ continueThreadsAfterServerUpdate: true, keepAwakeWhileAgentsWork: true, storageCleanup: rules, ...over });

function admin(over: Partial<AdminData> = {}): AdminData {
  const unused = async (): Promise<never> => { throw new Error("not used"); };
  return {
    settings: async () => engine(), updateSettings: async patch => engine({ ...patch, storageCleanup: { ...rules, ...patch.storageCleanup } }),
    diagnostics: unused, storage: async () => ({ databaseBytes: 2 * 1024 ** 2, reclaimableBytes: 0, lastCleanup: null }), runCleanup: async () => null,
    usage: async () => ({ pricing: "fresh", readAt: "t", sources: [{ provider: "claude", status: "ok", sessions: 2 }], buckets: [] }), refreshPrices: async () => {},
    keybindings: async () => ({}), setKeybinding: async (command, key) => (key === null ? {} : { [command]: key }),
    instance: unused, updateInstance: unused, addAccount: unused, projectSettings: unused, updateProjectSettings: unused,
    secrets: async () => ({ enabled: true, providers: [] }), addSecretProvider: unused, removeSecretProvider: unused, checkSecret: unused,
    scanSessions: async () => ({ candidates: [], truncated: false }), importSessions: unused, searchAcp: async () => [], addAcp: unused,
    ...over,
  };
}
const openSettings = async (name: string) => {
  fireEvent.click(await screen.findByRole("button", { name: en.account }));
  fireEvent.click(await screen.findByRole("tab", { name }));
};

afterEach(() => setShortcuts({}));

describe("the Settings pages the engine backs", () => {
  it("lists the new pages only when the host has the daemon routes", async () => {
    const { unmount } = render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: en.account }));
    await screen.findByRole("tab", { name: en["settingsUi.account"] });
    for (const key of ["saUsage", "saStorage", "saShortcuts", "saSecrets", "saImport", "saProjects"] as const) expect(screen.queryByRole("tab", { name: en[key] })).toBeNull();
    unmount();
    render(<App data={fixtureData({ admin: admin(), listProjects: async () => [] })} />);
    fireEvent.click(await screen.findByRole("button", { name: en.account }));
    for (const key of ["saUsage", "saStorage", "saShortcuts", "saSecrets", "saImport", "saProjects", "saGeneral"] as const) expect(await screen.findByRole("tab", { name: en[key] })).toBeTruthy();
  });

  it("keeps threads going after an update by switch, and puts the switch back when saving fails", async () => {
    const save = vi.fn()
      .mockResolvedValueOnce(engine({ continueThreadsAfterServerUpdate: false }))
      .mockRejectedValueOnce(new Error("down"));
    render(<App data={fixtureData({ admin: admin({ updateSettings: save }) })} />);
    await openSettings(en.saGeneral);
    const toggle = (await screen.findByRole("switch", { name: en.saContinue })) as HTMLInputElement;
    await waitFor(() => expect(toggle.checked).toBe(true));
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle.checked).toBe(false));
    expect(save).toHaveBeenCalledWith({ continueThreadsAfterServerUpdate: false });
    fireEvent.click(toggle);
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", en.saSaveFailed);
    expect(toggle.checked).toBe(false);
  });

  it("turns the automatic follow-up on unfinished asks off, and hides the switch from a daemon without it", async () => {
    const save = vi.fn(async () => engine({ askFollowUp: false }));
    const { unmount } = render(<App data={fixtureData({ admin: admin({ settings: async () => engine({ askFollowUp: true }), updateSettings: save }) })} />);
    await openSettings(en.saGeneral);
    const toggle = (await screen.findByRole("switch", { name: en.saAskFollowUp })) as HTMLInputElement;
    await waitFor(() => expect(toggle.checked).toBe(true));
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle.checked).toBe(false));
    expect(save).toHaveBeenCalledWith({ askFollowUp: false });
    unmount();
    render(<App data={fixtureData({ admin: admin() })} />);
    await openSettings(en.saGeneral);
    await screen.findByRole("switch", { name: en.saContinue });
    expect(screen.queryByRole("switch", { name: en.saAskFollowUp })).toBeNull();
  });

  it("opens the log folder and starts Arca at login from the shell", async () => {
    const openLogs = vi.fn(async () => {});
    const setLoginItem = vi.fn(async (open: boolean) => open);
    const system = { openLogs, loginItem: async () => false, setLoginItem,
      updates: { status: async () => ({ version: "0.1.0", feed: true, auto: true, state: "latest" as const, checkedAt: null }), check: async () => ({ version: "0.1.0", feed: true, auto: true, state: "latest" as const, checkedAt: 1 }), setAuto: async (auto: boolean) => ({ version: "0.1.0", feed: true, auto, state: "latest" as const, checkedAt: null }) } };
    render(<App data={fixtureData({ admin: admin(), system })} />);
    await openSettings(en.saGeneral);
    fireEvent.click(await screen.findByRole("button", { name: en.saOpenLogs }));
    expect(openLogs).toHaveBeenCalledOnce();
    const login = (await screen.findByRole("switch", { name: en.saLoginItem })) as HTMLInputElement;
    await waitFor(() => expect(login.disabled).toBe(false));
    fireEvent.click(login);
    await waitFor(() => expect(login.checked).toBe(true));
    expect(setLoginItem).toHaveBeenCalledWith(true);
    expect(await screen.findByText(en.saUpToDate)).toBeTruthy();
  });

  it("shows usage for the chosen period, by model, and says when nothing was found", async () => {
    const usage = vi.fn(async () => ({ pricing: "fresh" as const, readAt: "t", sources: [{ provider: "claude", status: "ok" as const, sessions: 3 }], buckets: [
      { day: "2026-12-02", provider: "claude", model: "opus", costUsd: 1.5, inputTokens: 1000, cachedTokens: 400, outputTokens: 200, unpriced: false, sessions: 1 },
      { day: "2026-12-03", provider: "claude", model: "sonnet", costUsd: 0.25, inputTokens: 5000, cachedTokens: 0, outputTokens: 800, unpriced: true, sessions: 2 },
    ] }));
    render(<LanguageProvider><UsagePage admin={admin({ usage })} /></LanguageProvider>);
    expect(await screen.findByText("$1.75")).toBeTruthy();
    expect(usage).toHaveBeenCalledWith(expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/), expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/), expect.any(String));
    const models = within(screen.getByRole("list", { name: en.saByModel })).getAllByRole("listitem");
    expect(models.map(row => row.textContent)).toEqual([expect.stringContaining("opus"), expect.stringContaining("sonnet")]);
    expect(screen.getByText(en.saUnpriced)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: en.saTokens }));
    expect(within(screen.getByRole("list", { name: en.saByModel })).getByText("5.8K")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: en.saMonth }));
    await waitFor(() => expect(usage).toHaveBeenCalledTimes(2));
  });

  it("shows recording audio, saves the retention age, and cleans only after a second press", async () => {
    const storage = { audioBytes: 3 * 1024 ** 2, eligibleBytes: 2 * 1024 ** 2, audioMeetings: 2, eligibleMeetings: 1,
      entries: [{ id: "old", title: "Retro", createdAt: 0, bytes: 2 * 1024 ** 2, eligible: true },
        { id: "new", title: null, createdAt: 1, bytes: 1024 ** 2, eligible: false }] };
    let savedDays = 0;
    const setRetention = vi.fn(async (days: number) => { savedDays = days; return days; });
    const audioStorage = vi.fn(async () => savedDays ? storage : { ...storage, eligibleBytes: 0, eligibleMeetings: 0, entries: [] });
    const clean = vi.fn(async () => ({ removed: 1, failed: 0, bytesFreed: 2 * 1024 ** 2, entries: [] }));
    const meetings = {
      audioStorage, audioRetention: async () => savedDays, setAudioRetention: setRetention, cleanAudio: clean,
    } as unknown as LocalMeetings;
    render(<LanguageProvider><StoragePage admin={admin()} meetings={meetings} /></LanguageProvider>);
    expect(await screen.findByText(formatBytes(3 * 1024 ** 2))).toBeTruthy();
    const age = selectTrigger(en.saRecAge);
    expect(selectValue(age)).toBe("0");
    const startClean = screen.getByRole("button", { name: en.saRecCleanupRun }) as HTMLButtonElement;
    expect(startClean.disabled).toBe(true);
    pickOption(en.saRecAge, en.saAfterDays.replace("{days}", "30"));
    await waitFor(() => expect(startClean.disabled).toBe(false));
    expect(setRetention).toHaveBeenCalledWith(30);
    expect(audioStorage).toHaveBeenCalledTimes(2);
    expect(within(screen.getByRole("region", { name: en.saRecordings })).getByText(formatBytes(2 * 1024 ** 2))).toBeTruthy();
    fireEvent.click(startClean);
    expect(clean).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: en.saRecCleanupConfirm }));
    await waitFor(() => expect(clean).toHaveBeenCalledOnce());
    const status = await screen.findByRole("status");
    const tail = en.saRecResult.slice(en.saRecResult.indexOf("{removed}")).replace("{removed}", "1").replace("{failed}", "0");
    expect(status.textContent).toContain(tail);
  });

  it("reports a failed retention read instead of a blank control", async () => {
    const storage = { audioBytes: 0, eligibleBytes: 0, audioMeetings: 0, eligibleMeetings: 0, entries: [] };
    const meetings = {
      audioStorage: async () => storage, audioRetention: async () => { throw new Error("offline"); },
      setAudioRetention: vi.fn(), cleanAudio: vi.fn(),
    } as unknown as LocalMeetings;
    render(<LanguageProvider><StoragePage admin={admin()} meetings={meetings} /></LanguageProvider>);
    const region = await screen.findByRole("region", { name: en.saRecordings });
    expect((await within(region).findByRole("alert")).textContent).toBe(en.loadError);
  });

  it("shows when the audio cleanup ran, not when the page last rendered", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    try {
      const ranAt = new Date("2026-03-04T05:06:00Z");
      vi.setSystemTime(ranAt);
      const storage = { audioBytes: 1024, eligibleBytes: 1024, audioMeetings: 1, eligibleMeetings: 1,
        entries: [{ id: "old", title: "Retro", createdAt: 0, bytes: 1024, eligible: true }] };
      const meetings = {
        audioStorage: async () => storage, audioRetention: async () => 30, setAudioRetention: vi.fn(),
        cleanAudio: async () => ({ removed: 1, failed: 0, bytesFreed: 1024, entries: [] }),
      } as unknown as LocalMeetings;
      const { rerender } = render(<LanguageProvider><StoragePage admin={admin()} meetings={meetings} /></LanguageProvider>);
      const startClean = await screen.findByRole("button", { name: en.saRecCleanupRun }) as HTMLButtonElement;
      await waitFor(() => expect(startClean.disabled).toBe(false));
      fireEvent.click(startClean);
      fireEvent.click(screen.getByRole("button", { name: en.saRecCleanupConfirm }));
      const region = screen.getByRole("region", { name: en.saRecordings });
      const shown = (await within(region).findByRole("status")).textContent;
      vi.setSystemTime(new Date("2026-05-06T07:08:00Z"));
      rerender(<LanguageProvider><StoragePage admin={admin()} meetings={meetings} /></LanguageProvider>);
      expect(within(region).getByRole("status").textContent).toBe(shown);
      expect(shown).toContain(dateAndTime(ranAt.toISOString(), "en"));
    } finally {
      vi.useRealTimers();
    }
  });

  it("changes cleanup rules and runs a cleanup only after a second press", async () => {
    const updateSettings = vi.fn(async (patch: Parameters<AdminData["updateSettings"]>[0]) => engine({ storageCleanup: { ...rules, ...patch.storageCleanup } }));
    const runCleanup = vi.fn(async () => null);
    render(<LanguageProvider><StoragePage admin={admin({ updateSettings, runCleanup })} /></LanguageProvider>);
    const logs = await findSelectTrigger(en.saLogsAge);
    await waitFor(() => expect(logs.disabled).toBe(false));
    pickOption(en.saLogsAge, en.saAfterDays.replace("{days}", "30"));
    await waitFor(() => expect(updateSettings).toHaveBeenCalledWith({ storageCleanup: { logsAfterDays: 30 } }));
    await waitFor(() => expect(selectValue(logs)).toBe("30"));
    fireEvent.click(screen.getByRole("button", { name: en.saCleanupRun }));
    expect(runCleanup).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: en.saCleanupConfirm }));
    await waitFor(() => expect(runCleanup).toHaveBeenCalledOnce());
  });

  it("records a new chord, refuses one another command uses, and can go back to the default", async () => {
    const setKeybinding = vi.fn(async (command: string, key: string | null) => (key === null ? {} : { [command]: key }));
    render(<LanguageProvider><ShortcutsPage admin={{ keybindings: async () => ({}), setKeybinding }} /></LanguageProvider>);
    const chat = await screen.findByRole("button", { name: `${en.scNewChat}: ⌘N` });
    fireEvent.click(chat);
    fireEvent.keyDown(window, { key: "k", code: "KeyK", metaKey: true });
    expect((await screen.findByRole("alert")).textContent).toBe(en.saShortcutTaken.replace("{name}", en.scPalette));
    expect(setKeybinding).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: "n", code: "KeyN", altKey: true, metaKey: true });
    expect((await screen.findByRole("alert")).textContent).toBe(en.saShortcutReserved);
    fireEvent.keyDown(window, { key: "j", code: "KeyJ", altKey: true, metaKey: true });
    await waitFor(() => expect(setKeybinding).toHaveBeenCalledWith("chat.new", "mod+alt+j"));
    fireEvent.click(await screen.findByRole("button", { name: en.saReset }));
    await waitFor(() => expect(setKeybinding).toHaveBeenLastCalledWith("chat.new", null));
    fireEvent.click(screen.getByRole("button", { name: `${en.scNewChat}: ⌘N` }));
    fireEvent.keyDown(window, { key: "a", code: "KeyA" });
    expect((await screen.findByRole("alert")).textContent).toBe(en.saShortcutNeedsModifier);
    fireEvent.keyDown(window, { key: "Escape", code: "Escape" });
    await waitFor(() => expect(screen.getByRole("button", { name: `${en.scNewChat}: ⌘N` })).toBeTruthy());
  });
});

describe("shortcuts follow the saved table", () => {
  const press = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);
  it("a moved shortcut runs from its new chord and its old chord goes quiet", async () => {
    const thread = (id: string): ChatThread => ({ id, title: id, createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${id}`, createdAt: "2026-11-30T09:00:00Z" }] });
    render(<App data={fixtureData({ admin: admin({ keybindings: async () => ({ "chat.new": "mod+alt+j" }) }), listChatThreads: async () => [thread("one")] })} />);
    fireEvent.click(await screen.findByRole("button", { name: "one" }));
    await screen.findByText("Body of one");
    await waitFor(() => expect(resolveChoice({ key: "j", code: "KeyJ", metaKey: true, ctrlKey: false, altKey: true, shiftKey: false })).toEqual({ command: "chat.new" }));
    press({ key: "n", code: "KeyN", metaKey: true });
    expect(screen.getByText("Body of one")).toBeTruthy();
    press({ key: "j", code: "KeyJ", metaKey: true, altKey: true });
    await waitFor(() => expect(screen.queryByText("Body of one")).toBeNull());
  });

  it("chords come from the physical key, so Option or Shift never change them", () => {
    expect(chordOf({ key: "ø", code: "KeyO", metaKey: true, ctrlKey: false, altKey: true, shiftKey: false })).toBe("mod+alt+o");
    expect(chordOf({ key: "{", code: "BracketLeft", metaKey: true, ctrlKey: false, altKey: false, shiftKey: true })).toBe("mod+shift+[");
    expect(chordOf({ key: "Shift", code: "ShiftLeft", metaKey: false, ctrlKey: false, altKey: false, shiftKey: true })).toBeNull();
    // Dvorak: the N key sits on another physical key but still types "n".
    expect(chordOf({ key: "n", code: "KeyL", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false })).toBe("mod+n");
    // Korean layout: the letter arrives as a jamo, so the physical key stands in.
    expect(chordOf({ key: "ㅜ", code: "KeyN", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false })).toBe("mod+n");
    expect(chordLabel("mod+shift+[")).toBe("⇧⌘[");
    expect(chordLabel("mod+alt+n")).toBe("⌥⌘N");
    expect(savable("n")).toBe(false);
    expect(savable("shift+n")).toBe(false);
    expect(savable("f6")).toBe(true);
    expect(savable("mod+escape")).toBe(false);
    expect(chordFor("chat.new", {})).toBe("mod+n");
    expect(chordFor("chat.new", { "chat.new": "" })).toBe("");
    expect(conflictFor("chat.new", "mod+k", {})?.command).toBe("commandPalette.toggle");
    expect(conflictFor("chat.new", "mod+k", { "commandPalette.toggle": "mod+p" })).toBeUndefined();
  });
});

describe("an agent's secret card", () => {
  const request = { id: "item-1", label: "Stripe test key", reason: "To run the checkout test.", url: "https://dashboard.stripe.com/keys", placeholder: "sk_test_…", fields: null };
  it("sends the value once, masked, and shows nothing of it afterwards", async () => {
    const onAnswer = vi.fn(async () => {});
    const open = vi.fn();
    render(<LanguageProvider><SecretCard request={request} onAnswer={onAnswer} onOpenLink={open} /></LanguageProvider>);
    fireEvent.click(screen.getByRole("button", { name: en.saSecretOpenPage }));
    expect(open).toHaveBeenCalledWith("https://dashboard.stripe.com/keys");
    const input = screen.getByLabelText(en.saSecretValue) as HTMLInputElement;
    expect(input.type).toBe("password");
    expect((screen.getByRole("button", { name: en.saSecretSave }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(input, { target: { value: "  sk_test_123  " } });
    fireEvent.click(screen.getByRole("button", { name: en.saSecretSave }));
    await waitFor(() => expect(onAnswer).toHaveBeenCalledWith({ type: "save", secret: "sk_test_123" }));
    expect(await screen.findByText(en.saSecretSent)).toBeTruthy();
    expect(screen.queryByDisplayValue("sk_test_123")).toBeNull();
  });

  it("declines without a value, takes several fields, and keeps the card when sending fails", async () => {
    const onAnswer = vi.fn().mockRejectedValueOnce(new Error("x")).mockResolvedValue(undefined);
    const multi = { ...request, fields: [{ name: "email", label: "Email", placeholder: null, secret: false }, { name: "pw", label: "Password", placeholder: null, secret: true }] };
    render(<LanguageProvider><SecretCard request={multi} onAnswer={onAnswer} /></LanguageProvider>);
    expect((screen.getByLabelText("Email") as HTMLInputElement).type).toBe("text");
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "a@b.test" } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "hunter2" } });
    fireEvent.click(screen.getByRole("button", { name: en.saSecretSave }));
    expect((await screen.findByRole("alert")).textContent).toBe(en.saSecretFailed);
    expect(onAnswer).toHaveBeenLastCalledWith({ type: "save", values: { email: "a@b.test", pw: "hunter2" } });
    fireEvent.click(screen.getByRole("button", { name: en.saSecretDecline }));
    await waitFor(() => expect(onAnswer).toHaveBeenLastCalledWith({ type: "decline" }));
  });
});

describe("providers and projects", () => {
  const claude: ChatProvider = { id: "claudeAgent", driver: "claudeAgent", name: "Claude", available: true, authStatus: "authenticated", state: "ready", models: [{ id: "claude-opus-5-5", name: "Opus", reasoningLevels: [], speedTiers: [] }], accessModes: ["full-access"], update: { current: "2.1.311", latest: "2.1.332" } };
  const instance: ProviderInstance = { id: "claudeAgent", driver: "claudeAgent", displayName: null, enabled: true, managed: false, binaryPath: null, homePath: null, shadowHomePath: null, launchArgs: "", customModels: [], environment: [{ name: "API_TOKEN", value: "", sensitive: true, redacted: true }] };

  it("signs out through the CLI, offers the update the engine found, and keeps a saved secret hidden", async () => {
    const providerAction = vi.fn(async () => null);
    const signOut = vi.fn(async () => true);
    const updateInstance = vi.fn(async (_id: string, patch: object) => ({ ...instance, ...patch }) as ProviderInstance);
    const data = fixtureData({
      admin: admin({ instance: async () => instance, updateInstance }), providerAction, listChatProviders: async () => [claude],
      providerLogin: { start: async () => ({ id: 1, driver: "claudeAgent", phase: "starting" }), state: async () => null, cancel: async () => {}, submitCode: async () => false, signOut },
    });
    render(<App data={data} />);
    await openSettings(en["settingsUi.providers"]);
    fireEvent.click(await screen.findByRole("button", { name: `${en.saManage} Claude` }));
    expect(await screen.findByPlaceholderText(en.saVarSaved)).toHaveProperty("disabled", true);
    expect(screen.queryByDisplayValue("hunter2")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: en.saUpdateTo.replace("{version}", "2.1.332") }));
    await waitFor(() => expect(providerAction).toHaveBeenCalledWith("claudeAgent", "update"));
    fireEvent.click(screen.getByRole("button", { name: en.saSignOut }));
    expect(signOut).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: en.saSignOutConfirm }));
    await waitFor(() => expect(signOut).toHaveBeenCalledWith("claudeAgent", undefined));
    fireEvent.change(screen.getByLabelText(en.saLaunchArgs), { target: { value: "--chrome" } });
    fireEvent.click(screen.getByRole("button", { name: en.saSave }));
    await waitFor(() => expect(updateInstance).toHaveBeenCalledWith("claudeAgent", { launchArgs: "--chrome" }));
  });

  it("saves only what changed in a project's settings and shows the engine's reason when it refuses", async () => {
    const project: ProjectSettings = { id: "p1", title: "Orchard", workspaceRoot: "/x", defaultModelSelection: null, defaultThreadEnvMode: null, autoPull: false, projectIcon: null, scripts: [], worktreeCleanup: { mode: "inherit", rules: null } };
    const update = vi.fn().mockRejectedValueOnce({ code: "engine", message: "Port 3000 is not a valid preview" })
      .mockImplementation(async (_id: string, patch: { scripts?: ProjectSettings["scripts"] }) => ({ ...project, scripts: patch.scripts ?? [] }));
    const data = fixtureData({ admin: admin({ projectSettings: async () => project, updateProjectSettings: update }), listProjects: async () => [{ id: "p1", title: "Orchard", workspaceRoot: "/x", canWorktree: true }], listChatProviders: async () => [claude] });
    render(<App data={data} />);
    await openSettings(en.saProjects);
    fireEvent.click(await screen.findByRole("button", { name: en.saAddAction }));
    const save = screen.getByRole("button", { name: en.saSave }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText(en.saActionName), { target: { value: "Dev" } });
    fireEvent.change(screen.getByLabelText(en.saActionCommand), { target: { value: "npm run dev" } });
    fireEvent.change(screen.getByLabelText(en.saActionPreview), { target: { value: "http://localhost:3000" } });
    fireEvent.click(save);
    expect((await screen.findByRole("alert")).textContent).toBe("Port 3000 is not a valid preview");
    fireEvent.click(save);
    await waitFor(() => expect(update).toHaveBeenLastCalledWith("p1", { scripts: [{ id: "action-1", name: "Dev", command: "npm run dev", icon: "play", runOnWorktreeCreate: false, previewUrl: "http://localhost:3000" }] }));
    expect(await screen.findByText(en.saSaved)).toBeTruthy();
  });

  it("maps a project's model, folder mode, icon and cleanup picks onto the saved settings", async () => {
    const project: ProjectSettings = { id: "p1", title: "Orchard", workspaceRoot: "/x", defaultModelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" }, defaultThreadEnvMode: "worktree", autoPull: false, projectIcon: null, scripts: [], worktreeCleanup: { mode: "inherit", rules: null } };
    const update = vi.fn(async () => project);
    const data = fixtureData({ admin: admin({ projectSettings: async () => project, updateProjectSettings: update }), listProjects: async () => [{ id: "p1", title: "Orchard", workspaceRoot: "/x", canWorktree: true }], listChatProviders: async () => [claude] });
    render(<App data={data} />);
    await openSettings(en.saProjects);
    expect((await findSelectTrigger(en.saDefaultModel)).textContent).toBe("Claude · Opus");
    expect(selectTrigger(en.saProject).textContent).toBe("Orchard");
    pickOption(en.saDefaultModel, en.saAppDefault);
    pickOption(en.saStartIn, en.saAppDefault);
    pickOption(en.saIcon, en.saIconLetters);
    pickOption(en.saIconColor, "teal");
    pickOption(en.saCleanupMode, en.saCleanupCustom);
    pickOption(en.saWorktreeAge, en.saAfterDays.replace("{days}", "14"));
    fireEvent.click(screen.getByRole("button", { name: en.saSave }));
    await waitFor(() => expect(update).toHaveBeenCalledExactlyOnceWith("p1", {
      defaultModelSelection: null, defaultThreadEnvMode: null, projectIcon: { kind: "monogram", text: "OR", color: "teal" },
      worktreeCleanup: { mode: "custom", rules: { worktreeKeepWhen: "uncommitted-changes", worktreeAfterDays: 14, worktreeSettledAfterDays: null, worktreeOnMerge: false, worktreeOnDelete: false, worktreeUnchanged: false } },
    }));
    // The saved project still reads as before, so the form is back to it; pick the model and an age again.
    await waitFor(() => expect(selectTrigger(en.saDefaultModel).textContent).toBe("Claude · Opus"));
    pickOption(en.saStartIn, en.saStartFolder);
    pickOption(en.saCleanupMode, en.saCleanupCustom);
    pickOption(en.saWorktreeAge, en.saNever);
    fireEvent.click(screen.getByRole("button", { name: en.saSave }));
    await waitFor(() => expect(update).toHaveBeenLastCalledWith("p1", {
      defaultThreadEnvMode: "local",
      worktreeCleanup: { mode: "custom", rules: { worktreeKeepWhen: "uncommitted-changes", worktreeAfterDays: null, worktreeSettledAfterDays: null, worktreeOnMerge: false, worktreeOnDelete: false, worktreeUnchanged: false } },
    }));
  });

  it("every new string has a Korean line", () => {
    const keys = Object.keys(en).filter(key => /^(sa|sc)[A-Z]/.test(key)) as (keyof typeof en)[];
    expect(keys.length).toBeGreaterThan(150);
    for (const key of keys) expect(catalogs.ko[key], key).toBeTruthy();
  });
});

describe("usage maths", () => {
  it("formats bytes, cost and tokens and groups buckets", () => {
    expect(formatBytes(1536)).toBe("2 KB");
    expect(formatBytes(3 * 1024 ** 3)).toBe("3.0 GB");
    expect(formatCost(0.004)).toBe("<$0.01");
    expect(formatCost(12.3)).toBe("$12.30");
    expect(formatTokens(1_250_000)).toBe("1.3M");
    expect(usageWindow("week", new Date(2026, 11, 3))).toEqual({ since: "2026-11-27", until: "2026-12-03" });
    expect(usageWindow("day", new Date(2026, 0, 5))).toEqual({ since: "2026-01-05", until: "2026-01-05" });
    const row = (model: string, costUsd: number, day = "2026-12-03") => ({ day, provider: "claude", model, costUsd, inputTokens: 10, cachedTokens: 5, outputTokens: 2, unpriced: false, sessions: 1 });
    expect(usageTotals([row("a", 1), row("b", 2)])).toMatchObject({ costUsd: 3, inputTokens: 20, outputTokens: 4 });
    expect(usageBy([row("a", 1), row("b", 2), row("a", 4)], "model").map(r => [r.key, r.costUsd])).toEqual([["a", 5], ["b", 2]]);
    expect(usageBy([row("a", 1, "2026-12-03"), row("a", 1, "2026-12-01")], "day").map(r => r.key)).toEqual(["2026-12-01", "2026-12-03"]);
  });
});



describe("text size, fonts and motion", () => {
  it("applies each choice to the page, keeps it across a reload, and resets to the defaults", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: en.account }));
    fireEvent.click(await screen.findByRole("tab", { name: en["settingsUi.appearance"] }));
    const root = document.documentElement;
    await findSelectTrigger(en.saInterfaceSize);
    pickOption(en.saInterfaceSize, "110%");
    expect(root.style.zoom).toBe("1.1");
    pickOption(en.saCodeSize, "14px");
    expect(root.style.getPropertyValue("--code-size")).toBe("14px");
    pickOption(en.saCodeFont, en.saFontMenlo);
    expect(root.style.getPropertyValue("--mono")).toContain("Menlo");
    pickOption(en.saInterfaceFont, en.saFontSystem);
    expect(root.style.getPropertyValue("--font")).toContain("-apple-system");
    fireEvent.click(screen.getByRole("switch", { name: en.saReduceMotion }));
    expect(root.dataset.motion).toBe("reduced");
    const saved = readTypography(localStorage.getItem(TYPOGRAPHY_KEY));
    expect(saved).toMatchObject({ zoom: 110, codeSize: 14, codeFamily: "menlo", family: "system", motion: "reduced" });
    expect(terminalFont(saved)).toEqual({ fontFamily: "Menlo, ui-monospace, monospace", fontSize: 12.5 });
    pickOption(en.saTerminalSize, "16px");
    expect(terminalFont().fontSize).toBe(16);
    fireEvent.click(screen.getByRole("button", { name: en.saResetText }));
    expect(root.style.zoom).toBe("");
    expect(root.style.getPropertyValue("--code-size")).toBe("");
    expect(root.dataset.motion).toBeUndefined();
  });

  it("falls back to the defaults for anything it does not recognise", () => {
    expect(readTypography("not json")).toEqual(DEFAULT_TYPOGRAPHY);
    expect(readTypography(JSON.stringify({ zoom: 300, codeSize: "big", family: "comic", codeFamily: 3, motion: "no" }))).toEqual(DEFAULT_TYPOGRAPHY);
    expect(readTypography(JSON.stringify({ zoom: 125 })).zoom).toBe(125);
  });
});
