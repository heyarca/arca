import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { SignInSnapshot } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, identity } from "./fixtures";

const labels = catalogs.en;
const linked = { state: { status: "linked", identity }, error: null } as const;

function openAccount() {
  fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.profile }));
}

it("subscribes before reading the snapshot and reacts to native polling without invoking check again", async () => {
  let snapshot: SignInSnapshot = { state: { status: "waiting" }, error: null };
  let invalidate!: () => void;
  const stop = vi.fn();
  const order: string[] = [];
  const checkSignIn = vi.fn(fixtureData().checkSignIn);
  const app = render(<App data={fixtureData({
    signInState: async () => { order.push("read"); return snapshot; },
    subscribeSignIn: async (callback) => { order.push("subscribe"); invalidate = callback; return stop; },
    checkSignIn,
  })} />);
  openAccount();
  await screen.findByText(labels.signInWaiting);
  expect(order).toEqual(["subscribe", "read"]);
  await act(async () => {
    snapshot = { state: { status: "waiting" }, error: { kind: "arca", error: { kind: "http", error: { kind: "requestFailed" } } } };
    invalidate();
  });
  expect(screen.getByRole("alert").textContent).toBe(labels.checkSignInError);
  expect(screen.getByRole("button", { name: labels.checkAgain })).toBeTruthy();
  await act(async () => { snapshot = linked; invalidate(); });
  expect(screen.getByText(identity.email)).toBeTruthy();
  expect(checkSignIn).not.toHaveBeenCalled();
  app.unmount();
  expect(stop).toHaveBeenCalledTimes(1);
});

it("does not show a late snapshot from before cancellation", async () => {
  let resolve!: (snapshot: SignInSnapshot) => void;
  let invalidate!: () => void;
  const read = vi.fn<() => Promise<SignInSnapshot>>()
    .mockResolvedValueOnce({ state: { status: "waiting" }, error: null })
    .mockImplementationOnce(() => new Promise((finish) => { resolve = finish; }));
  render(<App data={fixtureData({ signInState: read, subscribeSignIn: async (callback) => { invalidate = callback; return () => {}; } })} />);
  openAccount();
  await screen.findByText(labels.signInWaiting);
  await act(async () => invalidate());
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
