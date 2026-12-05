import type { BrowserWindow } from "electron";

type ActivityEvents = {
  on(event: "did-become-active", listener: () => void): unknown;
  isActive(): boolean;
};
type Window = Pick<BrowserWindow, "show" | "isDestroyed">;

/**
 * Shows a new window only once Arca is the active app. While macOS keeps Arca in the background, as after
 * `open -g` or a login-item launch, the window stays hidden and nothing comes forward or takes focus; it
 * appears, focused, when the person switches to Arca. A normal launch activates the app first, so its
 * window shows at once as before.
 *
 * `startHidden` (a login item, or `--hidden`) keeps only the first window back: it waits for the Dock
 * icon, which shows it through the `activate` handler. A window made later follows the rule above.
 */
export function windowShower(app: ActivityEvents, platform: NodeJS.Platform, startHidden = false) {
  let waiting: Window | null = null;
  let holdFirst = startHidden;
  app.on("did-become-active", () => {
    if (waiting && !waiting.isDestroyed()) waiting.show();
    waiting = null;
  });
  return (window: Window) => {
    if (holdFirst) { holdFirst = false; return; }
    if (platform !== "darwin" || app.isActive()) window.show();
    else waiting = window;
  };
}
