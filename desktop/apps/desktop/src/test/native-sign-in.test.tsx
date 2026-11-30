import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { SignInSnapshot } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity, snapshot, inAccountCard } from "./fixtures";

const labels = catalogs.en;
const linked = snapshot({ status: "linked", identity });

function openAccount() {
  fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.profile }));
}

it("subscribes before reading the snapshot and reacts to native polling without invoking check again", async () => {
  let currentSnapshot = snapshot({ status: "waiting" });
  let invalidate!: (value: SignInSnapshot) => void;
  const stop = vi.fn();
  const order: string[] = [];
  const checkSignIn = vi.fn(fixtureData().checkSignIn);
  const data = fixtureData({
    signInState: async () => { order.push("read"); return currentSnapshot; },
    subscribeSignIn: async (callback) => { order.push("subscribe"); invalidate = callback; return stop; },
    checkSignIn,
  });
  const app = render(<App data={data} />);
  openAccount();
  await screen.findByText(labels.signInWaiting);
  expect(order).toEqual(["subscribe", "read"]);
  await act(async () => {
    currentSnapshot = snapshot({ status: "waiting" }, { revision: 1, error: { kind: "arca", error: { kind: "http", error: { kind: "requestFailed" } } } });
    invalidate(currentSnapshot);
  });
  expect(screen.getByRole("alert").textContent).toBe(labels.checkSignInError);
  expect(screen.getByRole("button", { name: labels.checkAgain })).toBeTruthy();
  await act(async () => { currentSnapshot = { ...linked, revision: 2 }; invalidate(currentSnapshot); });
  expect(screen.getByText(identity.email, inAccountCard)).toBeTruthy();
  expect(checkSignIn).not.toHaveBeenCalled();
  app.unmount();
  expect(stop).toHaveBeenCalledTimes(1);
});

it("does not show a late snapshot from before cancellation", async () => {
  let resolve!: (snapshot: SignInSnapshot) => void;
  let invalidate!: (value: SignInSnapshot) => void;
  const read = vi.fn<() => Promise<SignInSnapshot>>()
    .mockResolvedValueOnce(snapshot({ status: "waiting" }))
    .mockImplementationOnce(() => new Promise((finish) => { resolve = finish; }));
  render(<App data={fixtureData({ signInState: read, subscribeSignIn: async (callback) => { invalidate = callback; return () => {}; } })} />);
  openAccount();
  await screen.findByText(labels.signInWaiting);
  await act(async () => invalidate(snapshot({ status: "waiting" }, { revision: 1 })));
  fireEvent.click(screen.getByRole("button", { name: labels.cancel }));
  expect(await screen.findByText(labels.signInCancelled)).toBeTruthy();
  await act(async () => resolve(linked));
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
});

it("retries local sign-out without showing the retired identity", async () => {
  const signOut = vi.fn(fixtureData().signOut).mockRejectedValueOnce({
    kind: "signOut", error: { kind: "secretStore", error: { kind: "unavailable" } },
  });
  render(<App data={fixtureData({ signInState: async () => linked, signOut })} />);
  openAccount();
  fireEvent.click(await screen.findByRole("button", { name: labels.signOut }));
  expect(await screen.findByText(labels.signOutError)).toBeTruthy();
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.retrySignOut }));
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.signIn }).disabled).toBe(false));
  expect(signOut).toHaveBeenCalledTimes(2);
});

it.each([false, true])("retires the old identity while the invalidating snapshot is pending (accountChanged=%s)", async (accountChanged) => {
  let invalidate!: (value: SignInSnapshot) => void;
  let finish!: (value: SignInSnapshot) => void;
  const incoming = accountChanged
    ? snapshot({ status: "idle" }, { revision: 1, relayGeneration: 3, error: { kind: "arca", error: { kind: "accountChanged" } } })
    : snapshot({ status: "linked", identity: { ...identity, userId: "another-fixture", email: "replacement@example.invalid" } }, { revision: 1, relayGeneration: 3 });
  let current = linked;
  let deferred = false;
  render(<App data={fixtureData({
    signInState: () => deferred ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve(current),
    subscribeSignIn: async (callback) => { invalidate = callback; return () => {}; },
  })} />);
  openAccount();
  expect(await screen.findByText(identity.email, inAccountCard)).toBeTruthy();
  await act(async () => { deferred = true; invalidate(incoming); });
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
  expect(screen.queryByRole("heading", { name: labels.sync })).toBeNull();
  await act(async () => { deferred = false; current = incoming; finish(incoming); });
  if (incoming.state.status === "linked") expect(await screen.findByText(incoming.state.identity.email, inAccountCard)).toBeTruthy();
  else expect(await screen.findByText(labels.accountChanged)).toBeTruthy();
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
});

it("rejects an old account event and an old snapshot even at the same relay generation", async () => {
  const olderSnapshot = { ...linked, revision: 7 };
  let notify!: (value: SignInSnapshot) => void;
  const read = vi.fn(async () => olderSnapshot);
  // A stable data identity keeps the hook's mount effect from re-reading on re-renders.
  const data = fixtureData({ signInState: read, subscribeSignIn: async (callback) => { notify = callback; return () => {}; } });
  render(<App data={data} />);
  openAccount();
  await screen.findByText(identity.email, inAccountCard);
  const reads = read.mock.calls.length;
  const invalidated = snapshot({ status: "idle" }, { revision: 8, error: { kind: "arca", error: { kind: "accountChanged" } } });
  await act(async () => { notify({ ...invalidated, revision: 6 }); });
  expect(read).toHaveBeenCalledTimes(reads);
  expect(screen.getByText(identity.email, inAccountCard)).toBeTruthy();
  await act(async () => { notify(invalidated); });
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
  expect(screen.getByText(labels.accountChanged)).toBeTruthy();
});

it("ignores a sign-in event from an older owner generation", async () => {
  const identityB = { ...identity, userId: "owner-b", email: "b@example.invalid" };
  let latest = snapshot({ status: "idle" }, { ownerGeneration: 5, revision: 10 });
  const read = vi.fn(async () => latest);
  let notify!: (event: SignInSnapshot) => void;
  const data = fixtureData({
    signInState: read,
    subscribeSignIn: async (callback) => { notify = callback; return () => {}; },
  });
  render(<App data={data} />);
  openAccount();

  // The current owner 6 links and the read confirms it.
  await act(async () => {
    latest = snapshot({ status: "linked", identity: identityB }, { ownerGeneration: 6, revision: 11 });
    notify(latest);
  });
  expect(await screen.findByText(identityB.email, inAccountCard)).toBeTruthy();
  const reads = read.mock.calls.length;

  // An event queued by the superseded owner 5 never applies, even when it is newer.
  await act(async () => {
    notify(snapshot({ status: "linked", identity }, { ownerGeneration: 5, revision: 12 }));
  });
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
  expect(read.mock.calls.length).toBe(reads);

  // The next event from the current owner applies.
  await act(async () => {
    latest = snapshot({ status: "linked", identity }, { ownerGeneration: 7, revision: 13 });
    notify(latest);
  });
  expect(await screen.findByText(identity.email, inAccountCard)).toBeTruthy();
});

it("does not apply a linked command reply after native invalidation", async () => {
  let current = snapshot({ status: "waiting" }, { revision: 1 });
  let notify!: (value: SignInSnapshot) => void;
  let finish!: (value: SignInSnapshot["state"]) => void;
  const read = vi.fn(async () => current);
  render(<App data={fixtureData({
    signInState: read,
    subscribeSignIn: async (callback) => { notify = callback; return () => {}; },
    checkSignIn: () => new Promise((resolve) => { finish = resolve; }),
  })} />);
  openAccount();
  fireEvent.click(await screen.findByRole("button", { name: labels.checkAgain }));
  await act(async () => {
    current = snapshot({ status: "idle" }, { revision: 2, error: { kind: "arca", error: { kind: "accountChanged" } } });
    notify(current);
  });
  const reads = read.mock.calls.length;
  await act(async () => finish(linked.state));
  expect(read).toHaveBeenCalledTimes(reads);
  expect(screen.getByText(labels.accountChanged)).toBeTruthy();
  expect(screen.queryByText(identity.email, inAccountCard)).toBeNull();
});

it("names the account row after Google sign-in", async () => {
  const named = snapshot({ status: "linked", identity: { ...identity, name: "Synthetic Person" } });
  render(<App data={fixtureData({ signInState: async () => named })} />);
  const chip = await screen.findByRole("button", { name: labels.account });
  await waitFor(() => expect(within(chip).getByText("Synthetic Person")).toBeTruthy());
  expect(within(chip).getByText(identity.email)).toBeTruthy();
});
