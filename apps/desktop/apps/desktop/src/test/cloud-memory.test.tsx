import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CloudSettings, DeviceOnly } from "../components/CloudMemory";
import type { CloudMemoryData, CloudStatus } from "../data/cloudMemory";
import { requestSettingsSection } from "../data/settingsNav";
import { useSignIn } from "../data/useSignIn";
import { Profile } from "../screens/Profile";
import { MemoryWiki } from "../screens/MemoryWiki";
import { LocalLibrary } from "../screens/LocalMeetings";
import en from "../strings/en.json";
import { fixtureData, identity, snapshot } from "./fixtures";
import { meetingHandoffFixture } from "./meeting-handoff-fixture";

const off: CloudStatus = { on: false, lastSync: null, records: 0, waiting: 0, erasing: false, reason: null };
const on: CloudStatus = { ...off, on: true, records: 12, waiting: 2, lastSync: Date.now() - 180000 };
function fixture(initial = off) {
  let current = initial;
  return {
    status: vi.fn(async () => current),
    enable: vi.fn<CloudMemoryData["enable"]>(async () => { current = on; return { on: true }; }),
    disable: vi.fn<CloudMemoryData["disable"]>(async () => { current = off; return { on: false, erasing: false, reason: null }; }),
    reads: vi.fn<CloudMemoryData["reads"]>(async () => ({ reads: [] })),
    export: vi.fn<CloudMemoryData["export"]>(async () => "saved"),
  } satisfies CloudMemoryData;
}
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const settings = (api: CloudMemoryData, account = "one") => <CloudSettings key={account} api={api} account={account} />;
const wiki = (api: CloudMemoryData, account?: string) => <MemoryWiki account={account} data={fixtureData({ cloudMemory: api })} />;

it("shows a loading status while sign-in is initializing", () => {
  const data = fixtureData({ signInState: () => new Promise(() => {}) });
  function View() { return <Profile data={data} signIn={useSignIn(data)} relay={null} />; }
  requestSettingsSection("memory");
  render(<View />);
  expect(within(screen.getByRole("tabpanel")).getByRole("status").textContent).toBe(en.loading);
});

it("puts cloud memory first, offering sign-in without contacting memory while signed out", async () => {
  const api = fixture();
  const startSignIn = vi.fn(async () => ({ status: "waiting" as const }));
  const data = fixtureData({ cloudMemory: api, startSignIn });
  function View() { return <Profile data={data} signIn={useSignIn(data)} relay={null} />; }
  requestSettingsSection("memory");
  render(<View />);
  await screen.findByText(en["cloudMemory.signedOut"]);
  expect(screen.getByRole("tabpanel").querySelector("section h3")?.textContent).toBe(en["cloudMemory.title"]);
  fireEvent.click(button(en.phoneOfferLink));
  await screen.findByText(en.phoneOfferWaiting);
  expect(api.status).not.toHaveBeenCalled();
  expect(startSignIn).toHaveBeenCalledOnce();
});

it("reads only the local checkpoint until consent and remembers a settings opt-in after turning off", async () => {
  const api = fixture();
  const data = fixtureData({ cloudMemory: api, signInState: async () => snapshot({ status: "linked", identity }) });
  function View() { return <Profile data={data} signIn={useSignIn(data)} relay={null} />; }
  requestSettingsSection("memory");
  const view = render(<View />);
  await screen.findByText(en["cloudMemory.intro"]);
  expect(api.status).toHaveBeenCalledOnce();
  for (const call of [api.reads, api.export, api.enable, api.disable]) expect(call).not.toHaveBeenCalled();
  fireEvent.click(button(en["cloudMemory.enable"]));
  await screen.findByText(en["cloudMemory.on"]);
  expect(api.enable).toHaveBeenCalledWith(false);
  expect(screen.getByText(/12 records.*3 minutes ago/)).toBeTruthy();
  expect(screen.getByText("2 waiting to send")).toBeTruthy();
  fireEvent.click(button(en["cloudMemory.disable"]));
  fireEvent.click(button(en["cloudMemory.copy"]));
  await screen.findByText(en["cloudMemory.intro"]);
  view.rerender(wiki(api, identity.userId));
  await act(async () => {});
  expect(screen.queryByText(en["cloudMemory.ask"])).toBeNull();
});

it.each(["copy", "everything"] as const)("confirms %s and waits for actual deletion", async kind => {
  const api = fixture(on);
  const erasing: CloudStatus = { ...off, erasing: true, reason: "offline" };
  api.disable.mockImplementation(async () => {
    api.status.mockResolvedValue(erasing);
    return { on: false, erasing: true, reason: "offline" };
  });
  render(settings(api));
  const trigger = await screen.findByRole("button", { name: en["cloudMemory.disable"] });
  fireEvent.click(trigger);
  const dialog = screen.getByRole("dialog", { name: en["cloudMemory.question"] });
  expect(within(dialog).getByText(en["cloudMemory.copyHelp"])).toBeTruthy();
  expect(within(dialog).getByText(en["cloudMemory.everythingHelp"])).toBeTruthy();
  fireEvent.click(button(en.cancel));
  expect(document.activeElement).toBe(trigger);
  expect(api.disable).not.toHaveBeenCalled();
  fireEvent.click(trigger);
  fireEvent.click(button(en[`cloudMemory.${kind}`]));
  await screen.findByText(en["cloudMemory.erasing"]);
  expect(api.disable).toHaveBeenCalledExactlyOnceWith(kind === "everything");
  expect(screen.queryByText(en["cloudMemory.enable"])).toBeNull();
  api.status.mockResolvedValue(off);
  fireEvent(document, new Event("visibilitychange"));
  await screen.findByText(en["cloudMemory.enable"]);
  expect(screen.queryByText(en["cloudMemory.erasing"])).toBeNull();
});

it("deletes from the server without turning on or moving first", async () => {
  const api = fixture();
  const view = render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.clear"]));
  // This Mac has no copy there, so only the whole is offered.
  expect(within(screen.getByRole("dialog")).queryByText(en["cloudMemory.copy"])).toBeNull();
  fireEvent.click(button(en["cloudMemory.everything"]));
  await waitFor(() => expect(api.disable).toHaveBeenCalledExactlyOnceWith(true));
  view.unmount();
  const other = fixture({ ...off, reason: "otherMac" });
  render(settings(other));
  fireEvent.click(await screen.findByText(en["cloudMemory.clear"]));
  fireEvent.click(button(en["cloudMemory.copy"]));
  await waitFor(() => expect(other.disable).toHaveBeenCalledExactlyOnceWith(false));
  expect(api.enable.mock.calls.length + other.enable.mock.calls.length).toBe(0);
});

it("explains takeover and sends it only after confirmation", async () => {
  const api = fixture({ ...off, reason: "otherMac" });
  render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.takeover"]));
  expect(screen.getByText(en["cloudMemory.moveHelp"])).toBeTruthy();
  expect(api.enable).not.toHaveBeenCalled();
  fireEvent.click(within(screen.getByRole("dialog")).getByText(en["cloudMemory.takeover"]));
  await screen.findByText(en["cloudMemory.on"]);
  expect(api.enable).toHaveBeenCalledExactlyOnceWith(true);
});

it.each(["off", "full", "offline", "signedOut"] as const)("explains %s without an automatic write", async reason => {
  const api = fixture({ ...(reason === "offline" ? on : off), reason });
  render(settings(api));
  await screen.findByText(reason === "signedOut" ? en["cloudMemory.relink"] : en[`cloudMemory.${reason}`]);
  expect(button(en[reason === "off" ? "cloudMemory.enable" : reason === "signedOut" ? "cloudMemory.account" : reason === "full" ? "cloudMemory.clear" : "cloudMemory.disable"])).toBeTruthy();
  expect(api.enable).not.toHaveBeenCalled();
  expect(api.disable).not.toHaveBeenCalled();
});

it("refreshes the local reason after a failed enable and does not claim success", async () => {
  const api = fixture();
  api.enable.mockImplementation(async () => {
    api.status.mockResolvedValue({ ...off, reason: "otherMac" });
    throw new Error();
  });
  render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.enable"]));
  await screen.findByText(en["cloudMemory.otherMac"]);
  expect(screen.queryByText(en["cloudMemory.on"])).toBeNull();
  // Trying the same again would not help; the reason says what does.
  expect(screen.queryByText(en["cloudMemory.failed"])).toBeNull();
});

it("opens the read log on request and returns focus on close", async () => {
  const api = fixture(on);
  const at = "2026-12-20T08:20:00Z";
  api.reads.mockResolvedValue({ reads: [{ at, who: "mac", why: "sync", count: 1 }, { at, who: "device", why: "phone", count: 2 },
    { at, who: "web", why: "export", count: 11 }] });
  render(settings(api));
  const trigger = await screen.findByText(en["cloudMemory.reads"]);
  expect(api.reads).not.toHaveBeenCalled();
  fireEvent.click(trigger);
  const table = within(await screen.findByRole("table"));
  for (const key of ["mac", "device", "web", "sync", "phone", "export"] as const) expect(table.getByText(en[`cloudMemory.${key}`])).toBeTruthy();
  expect(table.getByText("11")).toBeTruthy();
  expect(table.getAllByText(/Dec 20/)).toHaveLength(3);
  expect(screen.getByText(en["cloudMemory.privacy"])).toBeTruthy();
  fireEvent.click(button(en.closeSheet));
  expect(document.activeElement).toBe(trigger);
});

it.each(["md", "json"] as const)("exports %s only on request", async format => {
  const api = fixture(on);
  render(settings(api));
  const trigger = await screen.findByText(en["cloudMemory.export"]);
  fireEvent.click(trigger);
  expect(api.export).not.toHaveBeenCalled();
  fireEvent.click(button(en[`cloudMemory.${format}`]));
  await screen.findByText(en["cloudMemory.saved"]);
  expect(api.export).toHaveBeenCalledWith(format, expect.any(AbortSignal));
  expect(document.activeElement).toBe(trigger);
});

it("aborts private downloads when an account changes and ignores a slow checkpoint", async () => {
  const old = fixture(on), next = fixture();
  old.export.mockReturnValue(new Promise(() => {}));
  const view = render(settings(old));
  fireEvent.click(await screen.findByText(en["cloudMemory.export"]));
  fireEvent.click(button(en["cloudMemory.json"]));
  const signal = old.export.mock.calls[0]![1];
  let finish!: (state: CloudStatus) => void;
  next.status.mockReturnValue(new Promise(resolve => { finish = resolve; }));
  view.rerender(settings(next, "two"));
  expect(signal.aborted).toBe(true);
  view.rerender(settings(fixture(), "three"));
  await screen.findByText(en["cloudMemory.enable"]);
  await act(async () => finish(on));
  expect(screen.queryByText(en["cloudMemory.on"])).toBeNull();
});

it.each(["enable", "keep"] as const)("asks once per account after %s, including after a remount", async answer => {
  const api = fixture();
  const view = render(wiki(api));
  expect(api.status).not.toHaveBeenCalled();
  view.rerender(wiki(api, "one"));
  await screen.findByText(en["cloudMemory.ask"]);
  for (const call of [api.enable, api.disable, api.export, api.reads]) expect(call).not.toHaveBeenCalled();
  fireEvent.click(button(en[`cloudMemory.${answer}`]));
  await act(async () => {});
  expect(api.enable).toHaveBeenCalledTimes(answer === "enable" ? 1 : 0);
  expect(screen.queryByText(en["cloudMemory.ask"])).toBeNull();
  view.unmount();
  const fresh = fixture();
  const later = render(wiki(fresh, "one"));
  expect(fresh.status).not.toHaveBeenCalled();
  later.rerender(wiki(fresh, "two"));
  await screen.findByText(en["cloudMemory.ask"]);
  later.rerender(wiki(fresh, "one"));
  expect(screen.queryByText(en["cloudMemory.ask"])).toBeNull();
});

it.each([on, { ...off, erasing: true }, { ...off, lastSync: 100 }])("never offers an already used account", async status => {
  const api = fixture(status);
  const view = render(wiki(api, "one"));
  await act(async () => {});
  expect(screen.queryByText(en["cloudMemory.ask"])).toBeNull();
  view.unmount();
  const next = fixture();
  render(wiki(next, "one"));
  expect(next.status).not.toHaveBeenCalled();
});

it("keeps the switch beside Auto Yes on the recording and rolls back a failed save", async () => {
  const { data } = meetingHandoffFixture({ cloudMemory: fixture(on) });
  const api = data.localMeetings!;
  let fail!: () => void;
  const save = vi.fn<NonNullable<typeof api.deviceOnly>>().mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }))
    .mockResolvedValue({ deviceOnly: true });
  api.deviceOnly = save;
  api.autoYes = { read: vi.fn(), update: vi.fn(), choices: vi.fn(), excluded: async () => false, exclude: vi.fn() };
  render(<LocalLibrary api={api} data={data} query="" chrome={null} initial="sample-meeting" />);
  fireEvent.click(await screen.findByText(en.meetingOptions));
  await screen.findByText(en["autoYes.exclude"]);
  const toggle = await screen.findByRole<HTMLInputElement>("switch", { name: en["cloudMemory.deviceOnly"] });
  fireEvent.click(toggle);
  expect(toggle.disabled && toggle.checked).toBe(true);
  await act(async () => fail());
  expect(toggle.checked || toggle.disabled).toBe(false);
  expect(screen.getByText(en["cloudMemory.deviceFailed"])).toBeTruthy();
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(toggle.checked).toBe(true);
  expect(save).toHaveBeenLastCalledWith("sample-meeting", true);
  expect(screen.queryByText(en["cloudMemory.deviceFailed"])).toBeNull();
});

it("lets a recording be left out before cloud memory is on, and hides the switch while signed out", async () => {
  const save = vi.fn(async (_: string, deviceOnly: boolean) => ({ deviceOnly }));
  const api = fixture({ ...off, reason: "signedOut" });
  const view = render(<DeviceOnly cloud={api} save={save} id="a" initial={false} />);
  await act(async () => {});
  expect(screen.queryByRole("switch")).toBeNull();
  view.rerender(<DeviceOnly key="b" cloud={fixture()} save={save} id="b" initial={false} />);
  fireEvent.click(await screen.findByRole("switch"));
  await waitFor(() => expect(save).toHaveBeenCalledExactlyOnceWith("b", true));
  expect(api.enable).not.toHaveBeenCalled();
});

it("says why the switch waits while a recording is being transcribed", async () => {
  render(<DeviceOnly cloud={fixture(on)} save={() => new Promise(() => {})} id="a" initial={false} />);
  fireEvent.click(await screen.findByRole("switch"));
  expect(screen.queryByText(en["cloudMemory.deviceSaving"])).toBeNull();
  await screen.findByText(en["cloudMemory.deviceSaving"], {}, { timeout: 3000 });
});

it("retires an open deletion question if the writer has changed", async () => {
  const api = fixture(on);
  render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.disable"]));
  expect(screen.getByRole("dialog")).toBeTruthy();
  api.status.mockResolvedValue({ ...off, reason: "otherMac" });
  fireEvent(document, new Event("visibilitychange"));
  await screen.findByText(en["cloudMemory.takeover"]);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(api.disable).not.toHaveBeenCalled();
});

it("does not present a cancelled export as saved and cancels a slow read on close", async () => {
  const api = fixture(on);
  api.export.mockResolvedValue("cancelled");
  api.reads.mockReturnValue(new Promise(() => {}));
  render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.export"]));
  fireEvent.click(button(en["cloudMemory.md"]));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.queryByText(en["cloudMemory.saved"])).toBeNull();
  fireEvent.click(button(en["cloudMemory.reads"]));
  const signal = api.reads.mock.calls[0]![0];
  fireEvent.click(button(en.closeSheet));
  expect(signal.aborted).toBe(true);
});

it("does not show an empty log as a failure or a failure as an empty log", async () => {
  const api = fixture(on);
  render(settings(api));
  fireEvent.click(await screen.findByText(en["cloudMemory.reads"]));
  await screen.findByText(en["cloudMemory.empty"]);
  fireEvent.click(button(en.closeSheet));
  api.reads.mockRejectedValue(new Error());
  fireEvent.click(button(en["cloudMemory.reads"]));
  await screen.findByText(en.loadError);
  expect(screen.queryByText(en["cloudMemory.empty"])).toBeNull();
});

it("keeps the answer even when the initial enable fails", async () => {
  const api = fixture();
  api.enable.mockRejectedValue(new Error());
  const view = render(wiki(api, "one"));
  fireEvent.click(await screen.findByText(en["cloudMemory.enable"]));
  await screen.findByText(en["cloudMemory.offerFailed"]);
  view.unmount();
  render(wiki(api, "one"));
  expect(api.status).toHaveBeenCalledOnce();
  expect(screen.queryByText(en["cloudMemory.ask"])).toBeNull();
});
