import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { commands } from "../bindings";
import { desktopData } from "../data/contract";
import type { DesktopData, SignInSnapshot } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity, meeting, relayConnection, snapshot, inAccountCard } from "./fixtures";

const labels = catalogs.en;
const linked = (generation = 0, fields: Partial<SignInSnapshot> = {}) => snapshot({ status: "linked", identity }, { relayGeneration: generation, revision: generation, ...fields });

// Profile and Settings live in the account sheet behind the bottom-left account row.
async function open(place: "library" | "profile") {
  if (place === "profile") fireEvent.click(screen.getByRole("button", { name: labels.account }));
  else if (place === "library") await openLibrary();
  else fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels[place] }));
}

// Library is no longer in the nav: it opens from "See all" under Memory's recent recordings.
// The workspace remounts once sign-in resolves, so the click is retried until Library opens
// (Memory stays mounted but hidden while the Library chunk loads).
async function openLibrary() {
  fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }));
  let clicked = false;
  await waitFor(() => {
    const strip = document.querySelector<HTMLElement>(".memory-recent");
    const seeAll = strip ? within(strip).queryByRole("button", { name: labels.memorySeeAll }) : null;
    if (seeAll && document.querySelector<HTMLElement>(".memory")?.style.display !== "none") { fireEvent.click(seeAll); clicked = true; }
    expect(clicked && document.querySelector(".memory") === null).toBe(true);
  }, { timeout: 3000 });
}

// GitHub attach lives in the Devices & phone section of the settings sheet.
function openSettings() {
  fireEvent.click(within(screen.getByRole("tablist", { name: labels["settingsUi.sections"] })).getByRole("tab", { name: labels["settingsUi.devices"] }));
}

it("forwards the authoritative relay generation and repository to generated commands", async () => {
  const confirm = vi.spyOn(commands, "relayConfirmRepository").mockResolvedValue({ status: "ok", data: { generation: 8, value: relayConnection } });
  await expect(desktopData.confirmRepository(7, relayConnection.account.login, relayConnection.repository.fullName))
    .resolves.toMatchObject({ generation: 8 });
  expect(confirm).toHaveBeenCalledExactlyOnceWith(7, relayConnection.account.login, relayConnection.repository.fullName);
  const disconnect = vi.spyOn(commands, "relayDisconnect").mockResolvedValue({ status: "error", error: { kind: "stale" } });
  await expect(desktopData.disconnectRelay(8)).rejects.toEqual({ kind: "stale" });
  expect(disconnect).toHaveBeenCalledExactlyOnceWith(8);
});

it("does not call the relay when this build is not configured for GitHub", async () => {
  const restoreRelay = vi.fn(fixtureData().restoreRelay);
  render(<App data={fixtureData({ signInState: async () => linked(3, { relayConfigured: false }), restoreRelay })} />);
  open("profile");
  await screen.findByText(identity.email, inAccountCard);
  openSettings();
  expect(await screen.findByText(labels.relayNotConfigured)).toBeTruthy();
  expect(restoreRelay).not.toHaveBeenCalled();
});

it("drops a list response when a native generation event invalidates its attached repository", async () => {
  let current = linked(1);
  let notify!: (snapshot: SignInSnapshot) => void;
  let resolveList!: (result: Awaited<ReturnType<DesktopData["listMeetings"]>>) => void;
  const listMeetings = vi.fn<DesktopData["listMeetings"]>(() => new Promise((resolve) => { resolveList = resolve; }));
  render(<App data={fixtureData({
    signInState: async () => current,
    subscribeSignIn: async (callback) => { notify = callback; return () => {}; },
    restoreRelay: async (generation) => { current = linked(generation + 1); return { generation: generation + 1, value: relayConnection }; },
    listMeetings,
  })} />);
  await open("library");
  await waitFor(() => expect(listMeetings).toHaveBeenCalledTimes(1));
  await act(async () => {
    current = linked(3);
    notify(current);
    resolveList({ generation: 2, value: { kind: "ready", meetings: [meeting.summary] } });
  });
  expect(await screen.findByText(labels.relayStale)).toBeTruthy();
  expect(screen.queryByText(meeting.summary.title)).toBeNull();
});

it("shows retry-after seconds and keeps the attachment when a list is rate-limited", async () => {
  const listMeetings = vi.fn<DesktopData["listMeetings"]>().mockRejectedValue({ kind: "rateLimited", retryAfterSeconds: 15 });
  render(<App data={fixtureData({
    signInState: async () => linked(2),
    restoreRelay: async () => ({ generation: 3, value: relayConnection }),
    listMeetings,
  })} />);
  await open("library");
  expect(await screen.findByText(labels.relayRetryAfter.replace("{seconds}", "15"))).toBeTruthy();
  expect(listMeetings).toHaveBeenCalledTimes(1);
  open("profile");
  await screen.findByText(identity.email, inAccountCard);
  openSettings();
  expect(await screen.findByText(labels.syncOn)).toBeTruthy();
});

it("can retry local sign-out even when GitHub is offline", async () => {
  let current = linked(1);
  const restoreRelay = vi.fn<DesktopData["restoreRelay"]>()
    .mockImplementationOnce(async (generation) => {
      current = linked(generation + 1);
      return { generation: generation + 1, value: relayConnection };
    })
    .mockRejectedValue({ kind: "offline" });
  const signOut = vi.fn<DesktopData["signOut"]>()
    .mockImplementationOnce(async () => {
      current = linked(7, { error: { kind: "signOutRelay", error: { kind: "stale" } } });
      throw current.error;
    })
    .mockResolvedValue({ status: "idle" });
  render(<App data={fixtureData({ signInState: async () => current, signOut, restoreRelay })} />);
  open("profile");
  await screen.findByText(identity.email, inAccountCard);
  openSettings();
  await screen.findByText(labels.syncOn);
  fireEvent.click(within(screen.getByRole("tablist", { name: labels["settingsUi.sections"] })).getByRole("tab", { name: labels["settingsUi.account"] }));
  fireEvent.click(screen.getByRole("button", { name: labels.signOut }));
  expect(await screen.findByText(labels.signOutRelayError)).toBeTruthy();
  expect(screen.getByText(identity.email, inAccountCard)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.retrySignOut }));
  await waitFor(() => expect(signOut).toHaveBeenCalledTimes(2));
  expect(restoreRelay).toHaveBeenCalledTimes(1);
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
});

it("reports unreadable notes and shows the available transcript", async () => {
  render(<App data={fixtureData({
    signInState: async () => linked(2),
    restoreRelay: async () => ({ generation: 3, value: relayConnection }),
    listMeetings: async () => ({ generation: 3, value: { kind: "ready", meetings: [meeting.summary] } }),
    readMeeting: async () => ({ generation: 3, value: { kind: "ready", meeting: {
      ...meeting, summaryMarkdown: null, omittedNoteSections: ["actionItems", "decisions"],
    } } }),
  })} />);
  await open("library");
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(meeting.summary.title) }));
  expect(await screen.findByText(labels.omittedActionItems)).toBeTruthy();
  expect(screen.getByText(labels.omittedDecisions)).toBeTruthy();
  expect(screen.queryByText(labels.noNotes)).toBeNull();
  fireEvent.click(screen.getByRole("tab", { name: labels.transcript }));
  expect(screen.getByRole("heading", { name: labels.transcript })).toBeTruthy();
});

it("retries the repository list after authorization without polling the consumed device flow", async () => {
  const pollRelayAuthorization = vi.fn(fixtureData().pollRelayAuthorization);
  const listRepositories = vi.fn(fixtureData().listRepositories).mockRejectedValueOnce({ kind: "offline" });
  render(<App data={fixtureData({ signInState: async () => linked(), pollRelayAuthorization, listRepositories })} />);
  open("profile");
  await screen.findByText(identity.email, inAccountCard);
  openSettings();
  fireEvent.click(await screen.findByRole("button", { name: labels.continueWithGithub }));
  expect(await screen.findByText(labels.offline)).toBeTruthy();
  expect(screen.getByText(relayConnection.account.login)).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.checkAgain })).toBeNull();
  expect(screen.queryByRole("button", { name: labels.openGithub })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.refreshList }));
  expect(await screen.findByRole("button", { name: new RegExp(relayConnection.repository.fullName) })).toBeTruthy();
  expect(pollRelayAuthorization).toHaveBeenCalledTimes(1);
  expect(listRepositories).toHaveBeenCalledTimes(2);
});

it.each([
  ["deviceFlowDenied", labels.githubAuthorizationDenied], ["deviceFlowExpired", labels.githubAuthorizationExpired],
])("retains the %s reason without offering dead-code actions", async (kind, message) => {
  const pollRelayAuthorization = vi.fn(fixtureData().pollRelayAuthorization).mockRejectedValue({ kind });
  render(<App data={fixtureData({ signInState: async () => linked(), pollRelayAuthorization })} />);
  open("profile");
  await screen.findByText(identity.email, inAccountCard);
  openSettings();
  fireEvent.click(await screen.findByRole("button", { name: labels.continueWithGithub }));
  expect(await screen.findByText(message)).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.reconnect })).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.openGithub })).toBeNull();
  expect(screen.queryByRole("button", { name: labels.checkAgain })).toBeNull();
  expect(pollRelayAuthorization).toHaveBeenCalledTimes(1);
});
