import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { LocalLibrary, MeetingPreferences } from "../screens/LocalMeetings";
import type { ChatProvider } from "../data/contract";
import type { LocalDetail, LocalMeetings, MeetingGateway, MeetingGatewayUpdate, MeetingModel } from "../data/localMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";
import { openSelect, pickOption, selectOptions, selectTrigger, selectValue } from "./select";

const en = catalogs.en;
const apiModel = { provider: "local-codex", model: "gpt" };
const subscription = { provider: "codex", model: "gpt" };
const metered = { ...apiModel, allowMetered: true } as const;
const model = { id: "gpt", name: "GPT", reasoningLevels: [], speedTiers: [] };
const provider: ChatProvider = { id: subscription.provider, name: "Codex", available: true, subscription: true,
  meetingGateway: false, meetingSubscription: true, authStatus: "authenticated", accessModes: [], models: [model, { ...model, id: "api", name: "GPT · API" }] };
const gateway: ChatProvider = { ...provider, id: apiModel.provider, name: "Local Codex", meetingGateway: true, meetingSubscription: false,
  models: [{ ...model, meetingGateway: true }, { ...model, id: "unverified", name: "Unverified", meetingGateway: false }] };
const outsideGateway: ChatProvider = { ...gateway, id: "third-party-codex", name: "Third-party Codex", meetingGateway: false };
const id = ({ provider, model }: MeetingModel) => JSON.stringify([provider, model]);

function setup(initial: MeetingModel | null = null, phase: LocalDetail["meeting"]["phase"] = "failed") {
  let saved = initial;
  let catalog = [provider, gateway, outsideGateway];
  const meeting: LocalDetail["meeting"] = {
    id: "m", createdAt: 1, provider: null, model: null, error: null, notes: null, phase,
    segments: [{ startMs: 0, endMs: 100, text: "Synthetic transcript", channel: "mic" }],
    durationMs: 100, transcriptionMs: 1, notesMs: 0,
  };
  const detail: LocalDetail = { meeting, downloaded: 0, total: 0, actionRevision: "revision-a", canResummarize: true, noteModel: saved };
  const api = {
    model: vi.fn(async () => saved),
    setModel: vi.fn(async (choice: MeetingModel | null) => { saved = choice; return choice; }),
    list: vi.fn(async () => ({ meetings: [{ ...meeting, title: null, tldr: null }], promises: [] })),
    detail: vi.fn(async () => ({ ...detail, noteModel: saved })),
    import: vi.fn(), retry: vi.fn(async () => "m"), resummarize: vi.fn(async () => true),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
  } satisfies LocalMeetings;
  const readProviders = vi.fn(async () => catalog);
  const view = render(<><MeetingPreferences api={api} providers={readProviders} />
    <LocalLibrary api={api} data={fixtureData()} chrome={null} query="" /></>);
  return { api, readProviders, unmount: view.unmount, removeGateway: () => { catalog = [provider]; } };
}

const picker = () => selectTrigger(en.meetingModel);
const gatewayRoute = /^Local Codex: GPT \(Gateway/;
const choose = (route: RegExp) => pickOption(en.meetingModel, route);
// The route list renders only while the select is open; this waits for the catalog behind it.
const routesLoaded = () => waitFor(() => expect(selectOptions(en.meetingModel).some((name) => gatewayRoute.test(name))).toBe(true));
const allow = () => screen.getByRole<HTMLButtonElement>("button", { name: en.meetingModelAllowMetered });
const retry = () => screen.findByRole("button", { name: en.meetingRetry });

it("shows subscription and metered catalog routes but never writes consent on open, polling, selection, or Cancel", async () => {
  vi.useFakeTimers();
  try {
    const { api } = setup();
    await act(async () => {});
    const options = openSelect(en.meetingModel);
    expect(options.getByRole("option", { name: /Codex: GPT \(Subscription\)/ })).toBeTruthy();
    expect(options.queryByRole("option", { name: /^Codex: GPT \(API/ })).toBeNull();
    expect(options.queryByRole("option", { name: /^Third-party Codex/ })).toBeNull();
    expect(options.queryByRole("option", { name: /Unverified/ })).toBeNull();
    expect(options.getByRole("option", { name: gatewayRoute })).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(api.detail).toHaveBeenCalledTimes(2);
    expect(api.setModel).not.toHaveBeenCalled();
    expect(api.retry).not.toHaveBeenCalled();
    expect(api.resummarize).not.toHaveBeenCalled();
    choose(gatewayRoute);
    expect(allow().disabled).toBe(false);
    expect(api.setModel).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: en.cancel }));
    expect(selectValue(picker())).toBe("");
    expect(api.setModel).not.toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});

it("requires fresh consent even for a saved copy of the exact metered pair, then binds an explicit Retry to it", async () => {
  vi.useFakeTimers();
  try {
    const { api } = setup(apiModel);
    await act(async () => {});
    expect(screen.getByText(en.meetingModelPermissionNeeded)).toBeTruthy();
    expect(api.setModel).not.toHaveBeenCalled();
    choose(gatewayRoute);
    await act(async () => fireEvent.click(allow()));
    expect(api.setModel).toHaveBeenCalledExactlyOnceWith(metered);
    expect(api.retry).not.toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    fireEvent.click(screen.getByRole("button", { name: en.meetingRetry }));
    expect(api.retry).toHaveBeenCalledExactlyOnceWith("m", { expectedRevision: "revision-a", expectedNoteModel: metered });
    await act(async () => {});
  } finally { vi.useRealTimers(); }
});

it.each([true, false])("returns focus to the model selector after confirmation (saved: %s)", async saved => {
  const { api } = setup();
  if (!saved) api.setModel.mockRejectedValueOnce(new Error("synthetic failure"));
  await routesLoaded();
  choose(gatewayRoute);
  allow().focus();
  await act(async () => fireEvent.click(allow()));
  expect(document.activeElement).toBe(picker());
  expect(selectValue(picker())).toBe(saved ? id(apiModel) : "");
});

it("does not steal focus after the setting unmounts during a save", async () => {
  const { api, unmount } = setup();
  let resolve!: (value: MeetingModel) => void;
  api.setModel.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
  await routesLoaded();
  choose(gatewayRoute);
  fireEvent.click(allow());
  unmount();
  setup();
  await routesLoaded();
  const automatic = screen.getByRole("switch", { name: en.meetingAuto });
  automatic.focus();
  await act(async () => resolve(metered));
  expect(document.activeElement).toBe(automatic);
});

it("keeps a vanished route visible and revocable without selecting a different provider with the same model", async () => {
  const { api, readProviders, removeGateway } = setup(metered);
  await retry();
  await waitFor(() => expect(selectValue(picker())).toBe(id(apiModel)));
  removeGateway();
  await act(async () => { window.dispatchEvent(new Event("arca:providers-changed")); });
  expect(readProviders).toHaveBeenCalledTimes(2);
  expect(picker().textContent).toContain(apiModel.provider);
  expect(picker().textContent).toContain(en.aiAttention);
  expect(screen.getByText(en.meetingModelUnavailable)).toBeTruthy();
  expect(api.setModel).not.toHaveBeenCalled();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: en.meetingModelRevoke })));
  expect(api.setModel).toHaveBeenCalledExactlyOnceWith(null);
  expect(selectValue(picker())).toBe("");
});

it("does not save when a provider vanishes before the pending confirmation", async () => {
  const { api, removeGateway } = setup();
  await routesLoaded();
  choose(gatewayRoute);
  removeGateway();
  await act(async () => { window.dispatchEvent(new Event("arca:providers-changed")); });
  expect(allow().disabled).toBe(true);
  fireEvent.click(allow());
  expect(api.setModel).not.toHaveBeenCalled();
});

it("reports a stale manual Retry without fetching a new route and trying again automatically", async () => {
  const { api } = setup(metered);
  api.retry.mockRejectedValueOnce({ message: "The meeting model changed. Review it before trying again." });
  fireEvent.click(await retry());
  expect(await screen.findByText(en.meetingActionsRouteChanged)).toBeTruthy();
  expect(api.retry).toHaveBeenCalledExactlyOnceWith("m", { expectedRevision: "revision-a", expectedNoteModel: metered });
  expect(api.setModel).not.toHaveBeenCalled();
});

it.each([
  ["The selected meeting model is not ready on the AI Gateway. Check Settings and try again.", "meetingActionsGatewayRouteUnavailable"],
  ["Could not generate notes through the selected AI Gateway. Usage may have been billed.", "meetingActionsGatewayFailed"],
  ["The AI Gateway returned notes Arca could not use. Usage may have been billed.", "meetingActionsGatewayInvalidNotes"],
] as const)("localizes the gateway failure %s", async (message, copy) => {
  const { api } = setup(metered);
  api.retry.mockRejectedValueOnce({ message });
  fireEvent.click(await retry());
  expect(await screen.findByText(en[copy])).toBeTruthy();
  expect(screen.queryByText(message)).toBeNull();
});

it("offers a manual Generate notes action on a ready transcript without requesting re-summarization", async () => {
  const { api } = setup(metered, "transcriptReady");
  const generate = await screen.findByRole("button", { name: en.meetingActionsGenerate });
  expect(await screen.findByText(en.meetingActionsMeteredNotice)).toBeTruthy();
  expect(api.retry).not.toHaveBeenCalled();
  await act(async () => fireEvent.click(generate));
  expect(api.retry).toHaveBeenCalledExactlyOnceWith("m", { expectedRevision: "revision-a", expectedNoteModel: metered });
  expect(api.resummarize).not.toHaveBeenCalled();
});

it("saves another computer's gateway with a write-only token and reads the model routes again", async () => {
  let saved: MeetingModel | null = metered;
  let current: MeetingGateway = { origin: "http://127.0.0.1:8787", custom: false, hasToken: false };
  const api = {
    model: vi.fn(async () => saved),
    setModel: vi.fn(async (choice: MeetingModel | null) => { saved = choice; return choice; }),
    gateway: vi.fn(async () => current),
    setGateway: vi.fn(async ({ origin, token }: MeetingGatewayUpdate) => {
      // The daemon drops billing permission when the gateway changes.
      if ((origin ?? "http://127.0.0.1:8787") !== current.origin) saved = null;
      const next = origin ?? "http://127.0.0.1:8787";
      current = { origin: next, custom: origin !== null, hasToken: token === undefined ? current.hasToken && next === current.origin : token !== "" };
      return current;
    }),
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: vi.fn(), import: vi.fn(), retry: vi.fn(), resummarize: vi.fn(),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
  } satisfies LocalMeetings;
  const readProviders = vi.fn(async () => [provider, gateway]);
  render(<MeetingPreferences api={api} providers={readProviders} />);
  const address = await screen.findByRole<HTMLInputElement>("textbox", { name: en.meetingGateway });
  await waitFor(() => expect(address.disabled).toBe(false));
  expect(address.value).toBe("");
  expect(screen.getByText(en.meetingGatewayCurrent.replace("{origin}", "http://127.0.0.1:8787"))).toBeTruthy();
  const reads = readProviders.mock.calls.length;
  fireEvent.change(address, { target: { value: " http://studio.local:8787 " } });
  fireEvent.change(screen.getByLabelText(en.meetingGatewayToken), { target: { value: "fixture-token" } });
  fireEvent.click(screen.getByRole("button", { name: en.meetingGatewaySave }));
  await screen.findByText(en.meetingGatewayCurrent.replace("{origin}", "http://studio.local:8787"));
  expect(api.setGateway).toHaveBeenCalledExactlyOnceWith({ origin: "http://studio.local:8787", token: "fixture-token" });
  expect(screen.queryByDisplayValue("fixture-token")).toBeNull();
  expect(screen.getByLabelText<HTMLInputElement>(en.meetingGatewayToken).placeholder).toBe(en.meetingGatewayTokenSaved);
  await waitFor(() => expect(readProviders.mock.calls.length).toBeGreaterThan(reads));
  await waitFor(() => expect(api.model).toHaveBeenCalledTimes(2));
  expect(selectValue(picker())).toBe("");
  fireEvent.click(screen.getByRole("button", { name: en.meetingGatewayUseThisMac }));
  await screen.findByText(en.meetingGatewayCurrent.replace("{origin}", "http://127.0.0.1:8787"));
  expect(api.setGateway).toHaveBeenLastCalledWith({ origin: null });
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: en.meetingGateway }).value).toBe("");
  expect(screen.queryByRole("button", { name: en.meetingGatewayTokenRemove })).toBeNull();
});

it("keeps the typed address and reports a failed gateway save", async () => {
  const api = {
    gateway: vi.fn(async (): Promise<MeetingGateway> => ({ origin: "http://127.0.0.1:8787", custom: false, hasToken: false })),
    setGateway: vi.fn(async (): Promise<MeetingGateway> => { throw new Error("synthetic failure"); }),
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: vi.fn(), import: vi.fn(), retry: vi.fn(), resummarize: vi.fn(),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
  } satisfies LocalMeetings;
  render(<MeetingPreferences api={api} />);
  const address = await screen.findByRole<HTMLInputElement>("textbox", { name: en.meetingGateway });
  await waitFor(() => expect(address.disabled).toBe(false));
  fireEvent.change(address, { target: { value: "http://studio.local:8787" } });
  fireEvent.click(screen.getByRole("button", { name: en.meetingGatewaySave }));
  expect((await screen.findByRole("alert")).textContent).toBe(en.meetingGatewaySaveFailed);
  expect(address.value).toBe("http://studio.local:8787");
});

it("lets a person replace a gateway setting the daemon cannot read", async () => {
  let current: MeetingGateway = { origin: null, custom: true, hasToken: false };
  const api = {
    gateway: vi.fn(async () => current),
    setGateway: vi.fn(async ({ origin }: MeetingGatewayUpdate) => (current = { origin: origin ?? "http://127.0.0.1:8787", custom: origin !== null, hasToken: false })),
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: vi.fn(), import: vi.fn(), retry: vi.fn(), resummarize: vi.fn(),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
  } satisfies LocalMeetings;
  render(<MeetingPreferences api={api} />);
  expect((await screen.findByText(en.meetingGatewayUnreadable)).getAttribute("role")).toBe("alert");
  const address = screen.getByRole<HTMLInputElement>("textbox", { name: en.meetingGateway });
  expect(address.disabled).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: en.meetingGatewayUseThisMac }));
  await screen.findByText(en.meetingGatewayCurrent.replace("{origin}", "http://127.0.0.1:8787"));
  expect(api.setGateway).toHaveBeenCalledExactlyOnceWith({ origin: null });
});

it.each([
  ["this Mac's own gateway", { origin: "http://127.0.0.1:8787", custom: false, hasToken: false }, false],
  ["a gateway saved here", { origin: "http://studio.local:8787", custom: true, hasToken: true }, true],
  ["a saved gateway that cannot be read", { origin: null, custom: true, hasToken: false }, true],
  ["a failed read", null, true],
] as const)("folds the gateway away unless there is something to see: %s", async (_, saved, open) => {
  const api = {
    gateway: vi.fn(async (): Promise<MeetingGateway> => { if (!saved) throw new Error("synthetic failure"); return saved; }),
    setGateway: vi.fn(),
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: vi.fn(), import: vi.fn(), retry: vi.fn(), resummarize: vi.fn(),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
  } satisfies LocalMeetings;
  render(<MeetingPreferences api={api} />);
  const fold = (await screen.findByText(en.aiAdvanced)).closest("details")!;
  await within(fold).findByText(saved ? (saved.origin ? en.meetingGatewayCurrent.replace("{origin}", saved.origin) : en.meetingGatewayUnreadable) : en.meetingLoadError);
  expect(fold.open).toBe(open);
});

it("explains that audio upload depends on approval, not a configured key", async () => {
  const api = {
    list: vi.fn(async () => ({ meetings: [], promises: [] })),
    detail: vi.fn(), import: vi.fn(), retry: vi.fn(),
    automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (enable: boolean) => enable),
    scribe: vi.fn(async () => ({ scope: "fixture-scope", automatic: false })),
  } satisfies LocalMeetings;
  render(<MeetingPreferences api={api} />);
  expect(await screen.findByText(en.meetingPrivacy)).toBeTruthy();
  expect(screen.getByRole("button", { name: en.meetingScribeManage })).toBeTruthy();
  expect(api.scribe).not.toHaveBeenCalled();
});
