// The browser launcher against a mocked electron module: the manager never
// launches a real shell. Covers the https-only target policy (parity with
// the Rust browser_target), the window options and their security settings,
// the navigation guards, and the event stream the main window receives.

import { beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserWindow } from "electron";
import { browserTarget, createBrowserManager, guardShellWindow } from "../src/browserWindows";
import type { BrowserManager } from "../src/browserWindows";
import type { BrowserWindowEvent } from "../src/bridge";

// The fake the electron module is replaced with: instances record their
// options, wire handlers, and loaded URLs; tests drive events by emitting.
const { FakeBrowserWindow } = vi.hoisted(() => {
  class FakeWebContents {
    handlers = new Map<string, Array<{ once: boolean; fn: (...args: unknown[]) => void }>>();
    openHandler: ((details: unknown) => unknown) | null = null;
    on(name: string, fn: (...args: unknown[]) => void): this {
      return this.track(name, { once: false, fn });
    }
    once(name: string, fn: (...args: unknown[]) => void): this {
      return this.track(name, { once: true, fn });
    }
    private track(name: string, entry: { once: boolean; fn: (...args: unknown[]) => void }): this {
      const list = this.handlers.get(name) ?? [];
      list.push(entry);
      this.handlers.set(name, list);
      return this;
    }
    setWindowOpenHandler(handler: (details: unknown) => unknown): void {
      this.openHandler = handler;
    }
    emit(name: string, ...args: unknown[]): void {
      const list = [...(this.handlers.get(name) ?? [])];
      this.handlers.set(name, list.filter((entry) => !entry.once));
      for (const entry of list) entry.fn(...args);
    }
  }
  class FakeBrowserWindow {
    static instances: FakeBrowserWindow[] = [];
    static nextId = 1;
    static failNext = false;
    static reset(): void {
      FakeBrowserWindow.instances = [];
      FakeBrowserWindow.nextId = 1;
      FakeBrowserWindow.failNext = false;
    }
    id: number = FakeBrowserWindow.nextId;
    options: unknown;
    webContents = new FakeWebContents();
    loadedUrls: string[] = [];
    visible = false;
    destroyed = false;
    handlers = new Map<string, Array<{ once: boolean; fn: (...args: unknown[]) => void }>>();
    constructor(options: unknown) {
      if (FakeBrowserWindow.failNext) throw new Error("synthetic window failure");
      this.id = FakeBrowserWindow.nextId++;
      this.options = options;
      FakeBrowserWindow.instances.push(this);
    }
    on(name: string, fn: (...args: unknown[]) => void): this {
      return this.track(name, { once: false, fn });
    }
    once(name: string, fn: (...args: unknown[]) => void): this {
      return this.track(name, { once: true, fn });
    }
    private track(name: string, entry: { once: boolean; fn: (...args: unknown[]) => void }): this {
      const list = this.handlers.get(name) ?? [];
      list.push(entry);
      this.handlers.set(name, list);
      return this;
    }
    loadURL(url: string): Promise<unknown> {
      this.loadedUrls.push(url);
      return Promise.resolve();
    }
    show(): void {
      this.visible = true;
    }
    focus(): void {
      this.emit("focus");
    }
    close(): void {
      this.destroyed = true;
      this.emit("closed");
    }
    isDestroyed(): boolean {
      return this.destroyed;
    }
    emit(name: string, ...args: unknown[]): void {
      const list = [...(this.handlers.get(name) ?? [])];
      this.handlers.set(name, list.filter((entry) => !entry.once));
      for (const entry of list) entry.fn(...args);
    }
  }
  return { FakeBrowserWindow };
});

vi.mock("electron", () => ({ BrowserWindow: FakeBrowserWindow }));

const windows = BrowserWindow as unknown as typeof FakeBrowserWindow;

type FakeWindow = InstanceType<typeof FakeBrowserWindow>;

let events: BrowserWindowEvent[] = [];
let manager: BrowserManager;

beforeEach(() => {
  FakeBrowserWindow.reset();
  events = [];
  manager = createBrowserManager({ onEvent: (event) => events.push(event) });
});

function lastWindow(): FakeWindow {
  return windows.instances.at(-1)!;
}

function navigate(window: FakeWindow, url: string) {
  const event = { preventDefault: vi.fn() };
  window.webContents.emit("will-navigate", event, url);
  return event;
}

describe("browserTarget", () => {
  // The accept/reject lists mirror src-tauri/src/browser.rs tests, so the
  // Electron launcher refuses exactly what the Tauri command refuses.
  it("accepts https addresses with the same structure as external links", () => {
    for (const address of [
      "https://example.test/page?query=1#section",
      "https://10.0.0.1:8443/status",
      "https://[2001:db8::1]/",
      "https://예시.test/한글",
    ]) {
      expect(browserTarget(address)?.protocol).toBe("https:");
    }
  });

  it("refuses non-https, non-web, or malformed addresses", () => {
    for (const address of [
      "http://example.test/",
      "http://127.0.0.1:4000/sign-in?proof=synthetic-only",
      "https:/example.test",
      "javascript:alert(1)",
      "file:///tmp/index.html",
      "data:text/plain,hello",
      "arca-desktop://main",
      "https://user@example.test/",
      "",
    ]) {
      expect(browserTarget(address)).toBeNull();
    }
  });
});

describe("createBrowserManager", () => {
  it("refuses invalid links without creating a window", () => {
    const result = manager.browserOpenUrl("file:///tmp/index.html");
    expect(result).toEqual({ status: "error", error: { kind: "invalidLink" } });
    expect(windows.instances).toHaveLength(0);
    expect(events).toEqual([]);
  });

  it("opens one dedicated window per accepted address with the Tauri window shape", () => {
    const result = manager.browserOpenUrl("https://example.test/notes");
    expect(result).toEqual({ status: "ok", data: null });
    expect(windows.instances).toHaveLength(1);
    const window = lastWindow();
    expect(window.options).toMatchObject({
      title: "Arca Browser",
      width: 1024,
      height: 768,
      minWidth: 480,
      minHeight: 360,
      show: false,
      webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    expect(window.options).not.toHaveProperty("webPreferences.preload");
    // The address is loaded through the normalized URL.
    expect(window.loadedUrls).toEqual(["https://example.test/notes"]);
    expect(window.visible).toBe(false);
    // ready-to-show is a window event, not a webContents one.
    window.emit("ready-to-show");
    expect(window.visible).toBe(true);
    expect(events).toEqual([
      { type: "opened", id: window.id, url: "https://example.test/notes" },
    ]);
  });

  it("opens a further address in a further window with its own id", () => {
    manager.browserOpenUrl("https://first.test/");
    manager.browserOpenUrl("https://second.test/");
    const [first, second] = windows.instances;
    expect(windows.instances).toHaveLength(2);
    expect(second!.id).not.toBe(first!.id);
    expect(second!.loadedUrls).toEqual(["https://second.test/"]);
  });

  it("reports browserWindow when the window cannot be created", () => {
    FakeBrowserWindow.failNext = true;
    const result = manager.browserOpenUrl("https://example.test/");
    expect(result).toEqual({ status: "error", error: { kind: "browserWindow" } });
    expect(events).toEqual([]);
  });

  it("denies top-frame navigations outside the https web flow and admits user-driven ones", () => {
    manager.browserOpenUrl("https://example.test/");
    const window = lastWindow();
    const denied = navigate(window, "file:///tmp/index.html");
    expect(denied.preventDefault).toHaveBeenCalledExactlyOnceWith();
    const downgraded = navigate(window, "http://example.test/");
    expect(downgraded.preventDefault).toHaveBeenCalledExactlyOnceWith();
    const admitted = navigate(window, "https://example.test/next");
    expect(admitted.preventDefault).not.toHaveBeenCalled();
    expect(events).toEqual([{ type: "opened", id: window.id, url: "https://example.test/" }]);
  });

  it("denies page-initiated windows outright", () => {
    manager.browserOpenUrl("https://example.test/");
    expect(lastWindow().webContents.openHandler?.({ url: "https://popup.test/" })).toEqual({
      action: "deny",
    });
  });

  it("streams navigated, focused, and closed events for the window", () => {
    manager.browserOpenUrl("https://example.test/");
    const window = lastWindow();
    window.webContents.emit("did-navigate", {}, "https://example.test/other");
    window.focus();
    window.close();
    expect(events).toEqual([
      { type: "opened", id: window.id, url: "https://example.test/" },
      { type: "navigated", id: window.id, url: "https://example.test/other" },
      { type: "focused", id: window.id },
      { type: "closed", id: window.id },
    ]);
  });

  it("keeps ready-to-show showing the window exactly once", () => {
    manager.browserOpenUrl("https://example.test/");
    const window = lastWindow();
    window.emit("ready-to-show");
    window.emit("ready-to-show");
    expect(window.visible).toBe(true);
  });

  it("dispose closes the windows the manager still owns", () => {
    manager.browserOpenUrl("https://first.test/");
    manager.browserOpenUrl("https://second.test/");
    const [first, second] = windows.instances;
    manager.dispose();
    expect(first!.destroyed).toBe(true);
    expect(second!.destroyed).toBe(true);
    const closed = events.filter((event) => event.type === "closed");
    // Dispose walks the registry in insertion order.
    expect(closed).toEqual([
      { type: "closed", id: first!.id },
      { type: "closed", id: second!.id },
    ]);
    // A disposed manager holds nothing: a second dispose is a no-op.
    manager.dispose();
    expect(events.filter((event) => event.type === "closed")).toHaveLength(2);
  });
});

describe("guardShellWindow", () => {
  it("denies every renderer-initiated navigation and popup in the shell window", () => {
    const shell = new FakeBrowserWindow({});
    guardShellWindow(shell as unknown as BrowserWindow);
    const denied = navigate(shell, "https://example.test/");
    expect(denied.preventDefault).toHaveBeenCalledExactlyOnceWith();
    expect(shell.webContents.openHandler?.({ url: "https://popup.test/" })).toEqual({
      action: "deny",
    });
  });
});
