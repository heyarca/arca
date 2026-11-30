import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { DesktopData, MeetingList, Scoped, SignInState } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity, meeting, relayConnection, snapshot, inAccountCard } from "./fixtures";

const labels = catalogs.en;
const linked = async () => ({ status: "linked", identity }) satisfies SignInState;
const linkedSnapshot = async () => snapshot(await linked());
const attached: Partial<DesktopData> = {
  signInState: linkedSnapshot,
  restoreRelay: async () => ({ generation: 3, value: relayConnection }),
};

// Profile and Settings live in the account sheet behind the bottom-left account row.
async function open(place: "chat" | "library" | "profile") {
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

async function button(name: string) {
  const element = await screen.findByRole<HTMLButtonElement>("button", { name });
  await waitFor(() => expect(element.disabled).toBe(false));
  return element;
}

describe("Arca account", () => {
  it("waits for the browser and shows only the checked identity", async () => {
    render(<App data={fixtureData()} />);
    open("profile");
    fireEvent.click(await button(labels.signIn));
    expect(await screen.findByText(labels.signInWaiting)).toBeTruthy();
    expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
    fireEvent.click(await button(labels.checkAgain));
    expect(await screen.findByText(identity.email, inAccountCard)).toBeTruthy();
  });

  it("cancels without showing the identity from a late check", async () => {
    let finish!: (state: SignInState) => void;
    render(<App data={fixtureData({ checkSignIn: () => new Promise((resolve) => { finish = resolve; }) })} />);
    open("profile");
    fireEvent.click(await button(labels.signIn));
    fireEvent.click(await button(labels.checkAgain));
    fireEvent.click(await button(labels.cancel));
    expect(await screen.findByText(labels.signInCancelled)).toBeTruthy();
    await act(async () => { finish(await linked()); });
    expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
  });

  it.each([
    [async () => ({ status: "expired" } as const), labels.signInExpired],
    [async () => { throw new Error("synthetic"); }, labels.signInError],
  ])("reports expired and failed sign-in checks", async (checkSignIn, copy) => {
    render(<App data={fixtureData({ checkSignIn })} />);
    open("profile");
    fireEvent.click(await button(labels.signIn));
    fireEvent.click(await button(labels.checkAgain));
    expect(await screen.findByText(copy)).toBeTruthy();
    expect(await button(labels.signIn)).toBeTruthy();
  });

  it("shows the non-cancelable credential saving state", async () => {
    render(<App data={fixtureData({ checkSignIn: async () => ({ status: "saving" }) })} />);
    open("profile");
    fireEvent.click(await button(labels.signIn));
    fireEvent.click(await button(labels.checkAgain));
    expect(await screen.findByText(labels.connecting)).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.cancel })).toBeNull();
  });

  it("offers logout after an identity change without restoring the relay", async () => {
    const restoreRelay = vi.fn();
    render(<App data={fixtureData({ signInState: async () => snapshot({ status: "idle" }, {
      error: { kind: "arca", error: { kind: "accountChanged" } },
    }), restoreRelay })} />);
    open("profile");
    expect(await screen.findByText(labels.accountChanged)).toBeTruthy();
    expect(restoreRelay).not.toHaveBeenCalled();
    fireEvent.click(await button(labels.signOut));
    expect(await button(labels.signIn)).toBeTruthy();
  });
});

describe("GitHub attach and library", () => {
  async function confirmRepo(overrides: Partial<DesktopData> = {}) {
    render(<App data={fixtureData({ signInState: linkedSnapshot, ...overrides })} />);
    open("profile");
    await screen.findByText(identity.email, inAccountCard);
    openSettings();
    fireEvent.click(await button(labels.continueWithGithub));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(relayConnection.repository.fullName) }));
    expect(await screen.findByRole("heading", { name: labels.repoConfirmation })).toBeTruthy();
    expect(screen.getByText(relayConnection.account.login)).toBeTruthy();
    expect(screen.getByText(relayConnection.repository.fullName)).toBeTruthy();
    fireEvent.click(await button(labels.connectRepo));
  }

  it("shows the GitHub code and can reopen only its public approval page", async () => {
    const openMarkdownLink = vi.fn(async () => {});
    render(<App data={fixtureData({ signInState: linkedSnapshot, openMarkdownLink, startRelayAuthorization: async () => ({
      generation: 2, value: { userCode: "TEST-ONLY", verificationUrl: "https://fixture.invalid/authorize", intervalSeconds: 30, expiresInSeconds: 600 },
    }) })} />);
    open("profile");
    await screen.findByText(identity.email, inAccountCard);
    openSettings();
    fireEvent.click(await button(labels.continueWithGithub));
    expect(await screen.findByText("TEST-ONLY")).toBeTruthy();
    expect(screen.getByText("https://fixture.invalid/authorize")).toBeTruthy();
    expect(openMarkdownLink).not.toHaveBeenCalled();
    fireEvent.click(await button(labels.openGithub));
    expect(openMarkdownLink).toHaveBeenCalledExactlyOnceWith("https://fixture.invalid/authorize");
    fireEvent.click(await button(labels.cancel));
    expect(await button(labels.continueWithGithub)).toBeTruthy();
  });

  it("confirms the account and repo before offering the library's empty state", async () => {
    const confirmRepository = vi.fn(fixtureData().confirmRepository);
    await confirmRepo({ confirmRepository });
    expect(await screen.findByText(labels.syncOn)).toBeTruthy();
    expect(confirmRepository).toHaveBeenCalledWith(2, relayConnection.account.login, relayConnection.repository.fullName);
    await open("library");
    expect(await screen.findByText(labels.libraryUiEmptyList)).toBeTruthy();
  });

  it.each([
    ["wrongAccount", labels.wrongAccount], ["publicRepository", labels.publicRepoNotAllowed], ["invalidToken", labels.revoked],
  ])("refuses %s before requesting any meetings", async (kind, copy) => {
    const listMeetings = vi.fn(fixtureData().listMeetings);
    await confirmRepo({ listMeetings, confirmRepository: async () => { throw { kind }; } });
    expect(await screen.findByText(copy)).toBeTruthy();
    await open("library");
    expect(await button(labels.setUpSync)).toBeTruthy();
    expect(listMeetings).not.toHaveBeenCalled();
  });

  it("discards meeting results after logout and relink", async () => {
    let finish!: (list: Scoped<MeetingList>) => void;
    let current = await linked();
    const data = fixtureData({
      ...attached,
      restoreRelay: async (generation) => ({ generation: Math.max(3, generation), value: relayConnection }),
      signInState: async () => snapshot(current, { relayGeneration: 3 }),
      checkSignIn: async () => { current = { status: "linked", identity: { ...identity, userId: "next-synthetic-user" } }; return current; },
      listMeetings: vi.fn<DesktopData["listMeetings"]>()
        .mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
        .mockResolvedValue({ generation: 3, value: { kind: "empty" } }),
    });
    render(<App data={data} />);
    await open("library");
    await waitFor(() => expect(data.listMeetings).toHaveBeenCalledTimes(1));
    open("profile");
    fireEvent.click(await button(labels.signOut));
    fireEvent.click(await button(labels.signIn));
    fireEvent.click(await button(labels.checkAgain));
    await screen.findByText(identity.email, inAccountCard);
    openSettings();
    await screen.findByText(labels.syncOn);
    await open("library");
    await screen.findByText(labels.libraryUiEmptyList);
    await act(async () => { finish({ generation: 3, value: { kind: "ready", meetings: [meeting.summary] } }); });
    expect(screen.queryByText(meeting.summary.title)).toBeNull();
    expect(screen.getByText(labels.libraryUiEmptyList)).toBeTruthy();
  });

  it("distinguishes an offline empty cache from an empty repository", async () => {
    const listMeetings = vi.fn<DesktopData["listMeetings"]>(async () => ({ generation: 3, value: { kind: "offline", meetings: null } }));
    render(<App data={fixtureData({ ...attached, listMeetings })} />);
    await open("library");
    expect(await screen.findByText(labels.offlineNoCache)).toBeTruthy();
    expect(screen.queryByText(labels.emptyMeetings)).toBeNull();
    expect(listMeetings).toHaveBeenCalledTimes(1);
  });

  it("marks the cached list offline and shows speaker labels and notes without polling", async () => {
    const listMeetings = vi.fn<DesktopData["listMeetings"]>(async () => ({ generation: 3, value: { kind: "offline", meetings: [meeting.summary] } }));
    render(<App data={fixtureData({ ...attached, listMeetings, readMeeting: async () => ({ generation: 3, value: { kind: "ready", meeting } }) })} />);
    await open("library");
    expect(await screen.findByText(labels.offline)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(meeting.summary.title) }));
    expect(await screen.findByText(/Example notes/)).toBeTruthy();
    fireEvent.click(await screen.findByRole("tab", { name: labels.transcript }));
    expect(await screen.findByRole("heading", { name: labels.transcript })).toBeTruthy();
    expect(screen.getByText(meeting.segments[0]!.speakerName!)).toBeTruthy();
    expect(screen.getByText(meeting.segments[0]!.text)).toBeTruthy();
    expect(listMeetings).toHaveBeenCalledTimes(1);
  });
});
