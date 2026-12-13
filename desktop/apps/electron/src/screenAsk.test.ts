import { describe, expect, it, vi } from "vitest";
import { createScreenAsk, nearestDisplay, pickSource, SCREEN_ASK_ACCELERATOR,
  type ScreenAskDeps, type ScreenAskSource } from "./screenAsk";

const display = (id: number) => ({ id, size: { width: 1600, height: 900 }, scaleFactor: 2 });
const png = (length: number) => ({ isEmpty: () => length === 0, toPNG: () => Buffer.alloc(length, 7) });
const source = (displayId: string | undefined, length = 3): ScreenAskSource => ({ display_id: displayId, thumbnail: png(length) });

function fixture({ permission = true, registers = true, pref = false, sources }: {
  permission?: boolean; registers?: boolean; pref?: boolean; sources?: ScreenAskSource[];
} = {}) {
  const events: string[] = [];
  let prefValue = pref;
  let granted = permission;
  let trigger: (() => void) | null = null;
  let payload: unknown;
  const deps: ScreenAskDeps = {
    shortcut: {
      register: vi.fn((accelerator: string, callback: () => void) => {
        if (!registers) return false;
        events.push(`registered:${accelerator}`);
        trigger = callback;
        return true;
      }),
      unregister: vi.fn((accelerator: string) => {
        events.push(`unregistered:${accelerator}`);
        trigger = null;
      }),
    },
    screen: {
      getCursorScreenPoint: () => ({ x: 20, y: 30 }),
      getDisplayNearestPoint: vi.fn(() => display(2)),
    },
    capturer: { getSources: vi.fn(async () => sources ?? [source("2"), source("1")]) },
    permission: () => granted,
    openPermissionSettings: vi.fn(async () => { events.push("permission-settings"); }),
    send: vi.fn((channel: string, ...sent: unknown[]) => { events.push(`send:${channel}`); payload = sent[0]; }),
    present: vi.fn(() => { events.push("present"); }),
    pref: {
      read: () => prefValue,
      write: (value: boolean) => { events.push(`pref:${String(value)}`); prefValue = value; },
    },
  };
  return {
    deps, events,
    get trigger() { return trigger; },
    get payload() { return payload; },
    get prefValue() { return prefValue; },
    setPermission(value: boolean) { granted = value; },
  };
}

describe("screen ask", () => {
  it("stays off until the setting says otherwise", () => {
    const env = fixture({ pref: false });
    const controller = createScreenAsk(env.deps);
    const status = controller.start();
    expect(status.enabled).toBe(false);
    expect(status.registered).toBe(false);
    expect(env.deps.shortcut.register).not.toHaveBeenCalled();
    expect(env.events).toEqual([]);
  });

  it("uses ⌃⌥⌘A, which does not take over ⇧⌘A in Finder, Chrome, or Slack", () => {
    expect(SCREEN_ASK_ACCELERATOR.split("+").sort()).toEqual(["A", "Command", "Control", "Option"]);
  });

  it("registers at startup when the setting is on and reports permission", () => {
    const env = fixture({ pref: true, permission: false });
    expect(createScreenAsk(env.deps).start()).toEqual({
      enabled: true, registered: true, permission: "required", accelerator: SCREEN_ASK_ACCELERATOR,
    });
    expect(env.events).toEqual([`registered:${SCREEN_ASK_ACCELERATOR}`]);
  });

  it("enables through the persisted product setting and survives a restart", async () => {
    const first = fixture({});
    await createScreenAsk(first.deps).handle("enable");
    expect(first.events).toContain("pref:true");
    expect(first.prefValue).toBe(true);
    const second = fixture({ pref: true });
    expect(createScreenAsk(second.deps).start().registered).toBe(true);
  });

  it("reports a shortcut conflict instead of claiming the key", async () => {
    const env = fixture({ registers: false });
    const status = await createScreenAsk(env.deps).handle("enable");
    expect(status.enabled).toBe(true);
    expect(status.registered).toBe(false);
    expect(env.events).toEqual(["pref:true"]);
  });

  it("retries a conflicted registration on the next enable", async () => {
    const conflicted = fixture({ registers: false });
    await createScreenAsk(conflicted.deps).handle("enable");
    expect(conflicted.deps.shortcut.register).toHaveBeenCalledTimes(1);
    await createScreenAsk(conflicted.deps).handle("enable");
    expect(conflicted.deps.shortcut.register).toHaveBeenCalledTimes(2);
  });

  it("disables and forgets the shortcut", async () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    await controller.handle("disable");
    expect(env.events).toEqual([
      `registered:${SCREEN_ASK_ACCELERATOR}`,
      "pref:false",
      `unregistered:${SCREEN_ASK_ACCELERATOR}`,
    ]);
    expect((await controller.handle("status"))).toMatchObject({ enabled: false, registered: false });
  });

  it("captures the display under the cursor before Arca comes forward", async () => {
    const env = fixture({ pref: true, sources: [source("2"), source("1")] });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:captured"));
    // The pixels were taken (or the attempt failed) before the window shows.
    expect(env.events.indexOf("present")).toBeLessThan(env.events.indexOf("send:arca:screen-ask:captured"));
    const [options] = vi.mocked(env.deps.capturer.getSources).mock.calls[0]!;
    expect(options).toEqual({ types: ["screen"], thumbnailSize: { width: 3200, height: 1800 } });
    expect(env.payload).toBeUndefined();
    // The renderer takes the held capture once, whenever it starts listening.
    expect(controller.takeCaptured()).toEqual({ name: "Screen capture.png", bytes: new Uint8Array([7, 7, 7]) });
    expect(controller.takeCaptured()).toBeNull();
  });

  it("holds a capture and an unavailable notice for a renderer that is not listening yet", async () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:captured"));
    const denied = fixture({ pref: true, permission: false });
    const deniedController = createScreenAsk(denied.deps);
    deniedController.start();
    denied.trigger?.();
    await vi.waitFor(() => expect(denied.events).toContain("send:arca:screen-ask:unavailable"));
    // Nothing subscribed when the send went out; both results are still there.
    expect(controller.takeCaptured()?.name).toBe("Screen capture.png");
    expect(deniedController.takeUnavailable()).toBe(true);
    expect(deniedController.takeUnavailable()).toBe(false);
  });

  it("drops a held capture when the shortcut is turned off", async () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:captured"));
    await controller.handle("disable");
    expect(controller.takeCaptured()).toBeNull();
  });

  it("a denied permission is an unavailable notice, never an image", async () => {
    const env = fixture({ permission: false, pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:unavailable"));
    expect(env.deps.capturer.getSources).not.toHaveBeenCalled();
    expect(env.events).not.toContain("send:arca:screen-ask:captured");
    expect(env.events.indexOf("present")).toBeLessThan(env.events.indexOf("send:arca:screen-ask:unavailable"));
  });

  it("only opens System Settings on request and rechecks permission without capturing", async () => {
    const env = fixture({ permission: false });
    const controller = createScreenAsk(env.deps);
    controller.start();
    await controller.handle("enable");
    expect((await controller.handle("status")).permission).toBe("required");
    expect(env.deps.openPermissionSettings).not.toHaveBeenCalled();
    await controller.handle("permission-settings");
    expect(env.deps.openPermissionSettings).toHaveBeenCalledTimes(1);
    env.setPermission(true);
    expect((await controller.handle("status")).permission).toBe("granted");
    expect(env.deps.capturer.getSources).not.toHaveBeenCalled();
    vi.mocked(env.deps.openPermissionSettings).mockRejectedValueOnce(new Error("cannot open"));
    await expect(controller.handle("permission-settings")).rejects.toThrow("cannot open");
  });

  it.each(["revoked", "disabled and enabled"])("discards the in-flight image when access is %s", async reason => {
    const env = fixture({ pref: true });
    let finish!: (sources: ScreenAskSource[]) => void;
    const promise = new Promise<ScreenAskSource[]>(resolve => { finish = resolve; });
    vi.mocked(env.deps.capturer.getSources).mockReturnValueOnce(promise);
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    if (reason === "revoked") env.setPermission(false);
    else {
      await controller.handle("disable");
      await controller.handle("enable");
    }
    finish([source("2")]);
    await promise;
    expect(controller.takeCaptured()).toBeNull();
    expect(controller.takeUnavailable()).toBe(reason === "revoked");
    expect(env.events).not.toContain("send:arca:screen-ask:captured");
  });

  it("does not hand a waiting image to a late renderer after permission is revoked", async () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:captured"));
    env.setPermission(false);
    expect(controller.takeCaptured()).toBeNull();
    env.setPermission(true);
    expect(controller.takeCaptured()).toBeNull();
  });

  it("an empty frame is unavailable too", async () => {
    const env = fixture({ pref: true, sources: [source("2", 0)] });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:unavailable"));
    expect(env.events).not.toContain("send:arca:screen-ask:captured");
  });

  it("does not substitute a different screen for the display holding the cursor", async () => {
    expect(pickSource([source("9"), source("1")], "1")?.display_id).toBe("1");
    expect(pickSource([source("9"), source("1")], "2")).toBeNull();
    expect(nearestDisplay({
      getCursorScreenPoint: () => ({ x: 100, y: 100 }),
      getDisplayNearestPoint: () => display(3),
    }).id).toBe(3);
    const env = fixture({ pref: true, sources: [source("1")] });
    const controller = createScreenAsk(env.deps);
    controller.start();
    env.trigger?.();
    await vi.waitFor(() => expect(env.events).toContain("send:arca:screen-ask:unavailable"));
    expect(env.events).not.toContain("send:arca:screen-ask:captured");
  });

  it("answers status and refuses unknown operations", async () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    expect(await controller.handle("status")).toMatchObject({ registered: true });
    const events = env.events.length;
    await expect(controller.handle("capture-now")).rejects.toThrow("Unknown screen-ask operation");
    expect(env.events.slice(events)).toEqual([]);
  });

  it("stops cleanly for quit", () => {
    const env = fixture({ pref: true });
    const controller = createScreenAsk(env.deps);
    controller.start();
    controller.stop();
    expect(env.events).toEqual([
      `registered:${SCREEN_ASK_ACCELERATOR}`,
      `unregistered:${SCREEN_ASK_ACCELERATOR}`,
    ]);
    expect(env.trigger).toBeNull();
  });
});
