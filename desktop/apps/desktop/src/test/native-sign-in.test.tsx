import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { SignInSnapshot } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity, snapshot } from "./fixtures";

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
  const app = render(<App data={fixtureData({
    signInState: async () => { order.push("read"); return currentSnapshot; },
    subscribeSignIn: async (callback) => { order.push("subscribe"); invalidate = callback; return stop; },
    checkSignIn,
  })} />);
  openAccount();
  await screen.findByText(labels.signInWaiting);
  expect(order).toEqual(["subscribe", "read"]);
  await act(async () => {
    currentSnapshot = snapshot({ status: "waiting" }, { error: { kind: "arca", error: { kind: "http", error: { kind: "requestFailed" } } } });
    invalidate(currentSnapshot);
  });
  expect(screen.getByRole("alert").textContent).toBe(labels.checkSignInError);
  expect(screen.getByRole("button", { name: labels.checkAgain })).toBeTruthy();
  await act(async () => { currentSnapshot = linked; invalidate(currentSnapshot); });
  expect(screen.getByText(identity.email)).toBeTruthy();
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
  await act(async () => invalidate(snapshot({ status: "waiting" })));
  fireEvent.click(screen.getByRole("button", { name: labels.cancel }));
  expect(await screen.findByText(labels.signInCancelled)).toBeTruthy();
  await act(async () => resolve(linked));
  expect(screen.queryByText(identity.email)).toBeNull();
});

it("retries local sign-out without showing the retired identity", async () => {
  const signOut = vi.fn(fixtureData().signOut).mockRejectedValueOnce({
    kind: "signOut", error: { kind: "secretStore", error: { kind: "unavailable" } },
  });
  render(<App data={fixtureData({ signInState: async () => linked, signOut })} />);
  openAccount();
  fireEvent.click(await screen.findByRole("button", { name: labels.signOut }));
  expect(await screen.findByText(labels.signOutError)).toBeTruthy();
  expect(screen.queryByText(identity.email)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.retrySignOut }));
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.signIn }).disabled).toBe(false));
  expect(signOut).toHaveBeenCalledTimes(2);
});

it.each([false, true])("retires the old identity while the invalidating snapshot is pending (accountChanged=%s)", async (accountChanged) => {
  let invalidate!: (value: SignInSnapshot) => void;
  let finish!: (value: SignInSnapshot) => void;
  const incoming = accountChanged
    ? snapshot({ status: "idle" }, { relayGeneration: 3, error: { kind: "arca", error: { kind: "accountChanged" } } })
    : snapshot({ status: "linked", identity: { ...identity, userId: "another-fixture", email: "replacement@example.invalid" } }, { relayGeneration: 3 });
  let current = linked;
  let deferred = false;
  render(<App data={fixtureData({
    signInState: () => deferred ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve(current),
    subscribeSignIn: async (callback) => { invalidate = callback; return () => {}; },
  })} />);
  openAccount();
  expect(await screen.findByText(identity.email)).toBeTruthy();
  await act(async () => { deferred = true; invalidate(incoming); });
  expect(screen.queryByText(identity.email)).toBeNull();
  expect(screen.queryByRole("heading", { name: labels.sync })).toBeNull();
  await act(async () => { deferred = false; current = incoming; finish(incoming); });
  if (incoming.state.status === "linked") expect(await screen.findByText(incoming.state.identity.email)).toBeTruthy();
  else expect(await screen.findByText(labels.accountChanged)).toBeTruthy();
  expect(screen.queryByText(identity.email)).toBeNull();
});
