// Electron port of desktop/apps/desktop/src-tauri/src/browser.rs: the browser
// launcher opens every accepted address in its own dedicated BrowserWindow -
// external pages never load inside the main window, matching the Tauri
// command and BrowserAgentWindow.present() in the Swift app. Browser windows
// carry no preload and no IPC at all: the Tauri capabilities file grants the
// browser-N windows zero permissions, and the Electron equivalent is a bare,
// sandboxed webContents.

import { BrowserWindow } from "electron";
import type { BrowserOpenResult, BrowserWindowEvent } from "./bridge";
import { isExternalLink } from "./externalLinks";

const BROWSER_WINDOW_TITLE = "Arca Browser";
const BROWSER_WINDOW_WIDTH = 1024;
const BROWSER_WINDOW_HEIGHT = 768;
const BROWSER_WINDOW_MIN_WIDTH = 480;
const BROWSER_WINDOW_MIN_HEIGHT = 360;

/// Addresses a browser window may load: strictly https with the same
/// structural checks as external Markdown links (the Rust browser_target).
export function browserTarget(address: string): URL | null {
  if (!isExternalLink(address)) return null;
  try {
    const url = new URL(address);
    return url.protocol === "https:" ? url : null;
  } catch {
    return null;
  }
}

export interface BrowserManagerOptions {
  /// The shell forwards browser events to the main window's renderer over
  /// the arca:browser-event channel; the manager stays renderer-agnostic.
  onEvent?: (event: BrowserWindowEvent) => void;
}

export interface BrowserManager {
  /// Opens `url` in a dedicated browser window. Only https addresses are
  /// accepted; the result mirrors the Tauri browser_open_url command wire
  /// shape, including its error kinds.
  browserOpenUrl(url: string): BrowserOpenResult;
  /// Closes the windows the manager opened (used on shell shutdown and in
  /// tests; Electron also closes windows on quit by itself).
  dispose(): void;
}

export function createBrowserManager(options: BrowserManagerOptions = {}): BrowserManager {
  const { onEvent } = options;
  const windows = new Map<number, BrowserWindow>();

  const emit = (event: BrowserWindowEvent): void => {
    onEvent?.(event);
  };

  function openWindow(target: URL): BrowserWindow {
    const window = new BrowserWindow({
      width: BROWSER_WINDOW_WIDTH,
      height: BROWSER_WINDOW_HEIGHT,
      minWidth: BROWSER_WINDOW_MIN_WIDTH,
      minHeight: BROWSER_WINDOW_MIN_HEIGHT,
      title: BROWSER_WINDOW_TITLE,
      show: false,
      webPreferences: {
        // No preload: a browser window hosts plain web pages with zero shell
        // capabilities, and nothing of the shell crosses to them.
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
      },
    });
    window.once("ready-to-show", () => {
      if (!window.isDestroyed()) window.show();
    });
    void window.loadURL(target.toString());
    return window;
  }

  function attach(window: BrowserWindow): void {
    const contents = window.webContents;
    // Top-frame navigations load accepted web targets only, so a page cannot
    // walk the webContents to file:, custom handlers, or a scheme downgrade;
    // user-driven https links load. This is the runtime counterpart of the
    // Tauri capability split (browser windows hold no permissions).
    contents.on("will-navigate", (event, url) => {
      if (browserTarget(url) === null) event.preventDefault();
    });
    contents.on("did-navigate", (_event, url) => {
      emit({ type: "navigated", id: window.id, url });
    });
    // Pages cannot spawn windows of their own; target=_blank is denied.
    contents.setWindowOpenHandler(() => ({ action: "deny" }));
    window.on("focus", () => {
      emit({ type: "focused", id: window.id });
    });
    window.on("closed", () => {
      windows.delete(window.id);
      emit({ type: "closed", id: window.id });
    });
  }

  function browserOpenUrl(url: string): BrowserOpenResult {
    const target = browserTarget(url);
    if (target === null) return { status: "error", error: { kind: "invalidLink" } };
    let window: BrowserWindow;
    try {
      window = openWindow(target);
    } catch {
      return { status: "error", error: { kind: "browserWindow" } };
    }
    windows.set(window.id, window);
    attach(window);
    emit({ type: "opened", id: window.id, url: target.toString() });
    return { status: "ok", data: null };
  }

  function dispose(): void {
    for (const window of [...windows.values()]) {
      if (!window.isDestroyed()) window.close();
    }
    windows.clear();
  }

  return { browserOpenUrl, dispose };
}

/// The shell window is a single-page app: every renderer-initiated top-frame
/// navigation and every window.open is outside the user flow (links and the
/// browser launcher go through their own IPC), so both are denied outright.
export function guardShellWindow(window: BrowserWindow): void {
  window.webContents.on("will-navigate", (event) => {
    event.preventDefault();
  });
  window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
}
