import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_ARCA_ORIGIN, ElectronSignInController } from "./electronSignIn";
import { MockCloud } from "../test-support/mockCloud";
import type { SignInSnapshot } from "../../../desktop/src/data/contract";

const identity = {
  userId: "user-1",
  organizationId: "org-1",
  email: "user-1@arca.test",
  name: "User One",
  plan: "pro",
  stats: { sessionCount: 2, audioHours: 1.5 },
};

describe("ElectronSignInController", () => {
  let cloud: MockCloud;
  let origin: string;
  let store: Map<string, string>;
  let opened: string[];
  let failOpen: boolean;
  let snapshots: SignInSnapshot[];

  beforeEach(async () => {
    cloud = new MockCloud();
    origin = await cloud.start();
    store = new Map();
    opened = [];
    failOpen = false;
    snapshots = [];
  });

  afterEach(async () => {
    await cloud.stop();
  });

  const controller = (overrides: Partial<ConstructorParameters<typeof ElectronSignInController>[0]> = {}) => {
    const built = new ElectronSignInController({
      origin,
      shell: { openExternal: async (url) => {
        if (failOpen) throw new Error("no browser");
        opened.push(url);
      } },
      secrets: {
        get: async () => store.get("device") ?? null,
        set: async (record) => {
          store.set("device", record);
        },
        delete: async () => {
          store.delete("device");
        },
      },
      autoPoll: false,
      ...overrides,
    });
    built.subscribe((snapshot) => snapshots.push(snapshot));
    return built;
  };

  /// A second controller sharing the store, for restore scenarios.
  const restoreController = () =>
    new ElectronSignInController({
      origin,
      shell: { openExternal: async () => undefined },
      secrets: {
        get: async () => store.get("device") ?? null,
        set: async () => undefined,
        delete: async () => undefined,
      },
      autoPoll: false,
    });

  it("starts the browser flow and waits", async () => {
    const built = controller();
    const state = await built.start();
    expect(state).toEqual({ status: "waiting" });
    expect(opened).toHaveLength(1);
    expect(opened[0]).toBe(`${origin}/api/arca/auth/google?flow=mac&device=${encodeURIComponent(cloud.currentToken())}`);
    expect(built.snapshot()).toMatchObject({
      state: { status: "waiting" },
      error: null,
      relayGeneration: 0,
      relayConfigured: false,
      ownerGeneration: 0,
    });
    // A second start while waiting neither mints nor re-opens the browser.
    await expect(built.start()).resolves.toEqual({ status: "waiting" });
    expect(opened).toHaveLength(1);
    expect(cloud.requested.filter((request) => request.path === "/api/arca/device")).toHaveLength(1);
  });

  it("links when the cloud reports the device and persists the record", async () => {
    const built = controller();
    await built.start();
    cloud.linked = identity;
    const state = await built.checkAgain();
    expect(state).toEqual({ status: "linked", identity });
    expect(built.snapshot()).toMatchObject({ state: { status: "linked" }, error: null, ownerGeneration: 1 });
    expect(JSON.parse(store.get("device") ?? "null")).toEqual({
      token: cloud.currentToken(),
      owner: { userId: "user-1", organizationId: "org-1", email: "user-1@arca.test" },
    });
    const meRequest = cloud.requested.find((request) => request.path === "/api/arca/me");
    expect(meRequest?.headers["x-arca-device"]).toBe(cloud.currentToken());
    // Revisions increase strictly across every published snapshot.
    const revisions = snapshots.map((snapshot) => snapshot.revision);
    expect(revisions).toEqual([...new Set(revisions)].sort((left, right) => left - right));
    expect(snapshots.at(-1)?.state.status).toBe("linked");
  });

  it("stays waiting while the device is unlinked", async () => {
    const built = controller();
    await built.start();
    await expect(built.checkAgain()).resolves.toEqual({ status: "waiting" });
    expect(built.snapshot().error).toBeNull();
    expect(store.has("device")).toBe(false);
  });

  it("publishes a poll failure and keeps waiting", async () => {
    const built = controller();
    await built.start();
    cloud.meStatus = 503;
    await expect(built.checkAgain()).rejects
      .toEqual({ kind: "arca", error: { kind: "server", endpoint: "me", status: 503 } });
    expect(built.snapshot()).toMatchObject({
      state: { status: "waiting" },
      error: { kind: "arca", error: { kind: "server", endpoint: "me", status: 503 } },
    });
    cloud.meStatus = 200;
    await expect(built.checkAgain()).resolves.toEqual({ status: "waiting" });
  });

  it("restores a linked profile without a new mint", async () => {
    const first = controller();
    await first.start();
    cloud.linked = identity;
    await first.checkAgain();
    expect(store.has("device")).toBe(true);
    const again = restoreController();
    await expect(again.restore()).resolves.toEqual({ status: "linked", identity });
    expect(again.snapshot().ownerGeneration).toBe(1);
    expect(cloud.requested.filter((request) => request.path === "/api/arca/device")).toHaveLength(1);
  });

  it("reports accountChanged when the stored owner differs", async () => {
    const first = controller();
    await first.start();
    cloud.linked = identity;
    await first.checkAgain();
    store.set("device", JSON.stringify({
      token: cloud.currentToken(),
      owner: { userId: "user-B", organizationId: "org-B" },
    }));
    const again = restoreController();
    await expect(again.restore()).rejects
      .toEqual({ kind: "arca", error: { kind: "accountChanged" } });
    expect(again.snapshot()).toMatchObject({
      state: { status: "idle" },
      error: { kind: "arca", error: { kind: "accountChanged" } },
    });
  });

  it("falls back to idle when the cloud no longer knows the device", async () => {
    const first = controller();
    await first.start();
    expect(store.has("device")).toBe(false);
    cloud.linked = identity;
    await first.checkAgain();
    cloud.linked = null;
    const again = restoreController();
    await expect(again.restore()).resolves.toEqual({ status: "idle" });
    expect(again.snapshot().error).toBeNull();
  });

  it("refuses a stored record that is not a device token", async () => {
    store.set("device", "garbage");
    const again = restoreController();
    await expect(again.restore()).rejects
      .toEqual({ kind: "arca", error: { kind: "invalidCredential" } });
    expect(again.snapshot()).toMatchObject({
      state: { status: "idle" },
      error: { kind: "arca", error: { kind: "invalidCredential" } },
    });
  });

  it("expires the attempt at the lifetime deadline", async () => {
    const built = controller({ lifetimeMs: 20 });
    await built.start();
    await new Promise((resolve) => setTimeout(resolve, 40));
    expect(built.snapshot().state.status).toBe("expired");
    await expect(built.checkAgain()).resolves.toEqual({ status: "expired" });
  });

  it("cancels a waiting attempt", async () => {
    const built = controller();
    await built.start();
    expect(built.cancel()).toEqual({ status: "cancelled" });
    expect(built.snapshot().state.status).toBe("cancelled");
  });

  it("reports openBrowser when the shell cannot open", async () => {
    failOpen = true;
    const built = controller();
    await expect(built.start()).rejects.toEqual({ kind: "openBrowser" });
    expect(built.snapshot()).toMatchObject({
      state: { status: "cancelled" },
      error: { kind: "openBrowser" },
    });
    expect(store.has("device")).toBe(false);
  });

  it("refuses a non-canonical browser origin before minting", async () => {
    const built = controller({ origin: "https://evil.example" });
    await expect(built.start()).rejects
      .toEqual({ kind: "arca", error: { kind: "unsupportedBrowserOrigin" } });
    expect(cloud.requested).toHaveLength(0);
  });

  it("refuses an origin that is not an https root URL", () => {
    expect(() => controller({ origin: "not a url" })).toThrow();
    expect(() => controller({ origin: "http://arca.test" })).toThrow();
  });

  it("maps a mint failure to the server error", async () => {
    cloud.mintStatus = 500;
    const built = controller();
    await expect(built.start()).rejects
      .toEqual({ kind: "arca", error: { kind: "server", endpoint: "mintDevice", status: 500 } });
    expect(built.snapshot().state.status).toBe("idle");
  });

  it("signs out, deletes the record and advances the owner generation", async () => {
    const built = controller();
    await built.start();
    cloud.linked = identity;
    await built.checkAgain();
    expect(built.ownerGeneration()).toBe(1);
    await expect(built.signOut()).resolves.toEqual({ status: "idle" });
    expect(store.has("device")).toBe(false);
    expect(built.snapshot()).toMatchObject({ state: { status: "idle" }, ownerGeneration: 2, error: null });
  });

  it("refuses sign-out while the credential is saving", async () => {
    let releaseSet!: () => void;
    let startedSaving!: () => void;
    const setGate = new Promise<void>((resolve) => { releaseSet = resolve; });
    const saving = new Promise<void>((resolve) => { startedSaving = resolve; });
    const built = controller({ secrets: {
      get: async () => store.get("device") ?? null,
      set: async (record) => {
        startedSaving();
        await setGate;
        store.set("device", record);
      },
      delete: async () => { store.delete("device"); },
    } });
    await built.start();
    cloud.linked = identity;
    const checking = built.checkAgain();
    try {
      await Promise.race([saving, checking]);
      expect(built.snapshot().state.status).toBe("saving");
      await expect(built.signOut()).rejects
        .toEqual({ kind: "arca", error: { kind: "signOutWhileSaving" } });
    } finally {
      releaseSet();
      await checking;
    }
    await expect(checking).resolves.toEqual({ status: "linked", identity });
    expect(store.has("device")).toBe(true);
  });

  it("keeps the default origin constant", () => {
    expect(DEFAULT_ARCA_ORIGIN).toBe("https://arca-the-zone-bio.vercel.app");
  });
});
