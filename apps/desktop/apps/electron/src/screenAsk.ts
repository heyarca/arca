// "Ask about a screen": one explicitly enabled global shortcut that captures
// the screen the person is looking at and hands the picture to the renderer
// as an ordinary chat draft attachment. Nothing is written to disk, nothing
// is uploaded, and the periodic screen-snapshot loop is untouched: the PNG
// lives in memory until the renderer puts it in the draft, and only Send can
// send it. The capture always completes before Arca comes forward, so the
// answer is about the app the user was actually looking at.

// ⌃⌥⌘A: no stock macOS or common app shortcut uses it, so the global key
// does not take over ⇧⌘A in Finder, Chrome, or Slack.
export const SCREEN_ASK_ACCELERATOR = "Control+Option+Command+A";
export const SCREEN_ASK_CAPTURED = "arca:screen-ask:captured";
export const SCREEN_ASK_UNAVAILABLE = "arca:screen-ask:unavailable";
const CAPTURE_NAME = "Screen capture.png";

export type ScreenAskDisplay = {
  id: number;
  size: { width: number; height: number };
  scaleFactor: number;
};

export type ScreenAskSource = {
  display_id?: string;
  thumbnail: { isEmpty(): boolean; toPNG(): Buffer };
};

export interface ScreenAskDeps {
  shortcut: { register(accelerator: string, callback: () => void): boolean; unregister(accelerator: string): void };
  screen: {
    getCursorScreenPoint(): { x: number; y: number };
    getDisplayNearestPoint(point: { x: number; y: number }): ScreenAskDisplay;
  };
  capturer: { getSources(options: { types: ["screen"]; thumbnailSize: { width: number; height: number } }): Promise<ScreenAskSource[]> };
  permission(): boolean;
  openPermissionSettings(): Promise<void> | void;
  /// Tells the renderer a result is waiting; it takes it with take-captured / take-unavailable.
  send(channel: string): void;
  /// Brings Arca forward; called only after the capture (or its failure).
  present(): void;
  /// The persisted product setting ("the shortcut is enabled"), owned by the shell.
  pref: { read(): boolean; write(value: boolean): void };
}

export type ScreenAskStatus = {
  enabled: boolean;
  /// The shortcut is live; false means another app holds the key combination.
  registered: boolean;
  permission: "granted" | "required";
  accelerator: string;
};

export type ScreenAskCapture = { name: string; bytes: Uint8Array };

export function createScreenAsk(deps: ScreenAskDeps) {
  let enabled = deps.pref.read();
  let live = false;
  let capturing = false;
  let generation = 0;
  // The renderer may not listen yet (the shortcut just created the window), so
  // the last result waits here until the renderer takes it.
  let heldCapture: ScreenAskCapture | null = null;
  let heldUnavailable = false;

  const status = (): ScreenAskStatus => ({
    enabled,
    registered: live,
    permission: deps.permission() ? "granted" : "required",
    accelerator: SCREEN_ASK_ACCELERATOR,
  });

  function activate(): boolean {
    if (live) return true;
    const registered = deps.shortcut.register(SCREEN_ASK_ACCELERATOR, () => { void capture(); });
    live = registered;
    return registered;
  }

  function deactivate(): void {
    if (live) deps.shortcut.unregister(SCREEN_ASK_ACCELERATOR);
    live = false;
    generation++;
    heldCapture = null;
    heldUnavailable = false;
  }

  function unavailable(): void {
    heldCapture = null;
    heldUnavailable = true;
    deps.present();
    deps.send(SCREEN_ASK_UNAVAILABLE);
  }

  /// The one capture: the display under the cursor, at its full pixel size.
  async function capture(): Promise<void> {
    if (!live || capturing) return;
    capturing = true;
    const attempt = generation;
    try {
      if (!deps.permission()) { unavailable(); return; }
      const display = nearestDisplay(deps.screen);
      const sources = await deps.capturer.getSources({
        types: ["screen"],
        thumbnailSize: {
          width: Math.round(display.size.width * display.scaleFactor),
          height: Math.round(display.size.height * display.scaleFactor),
        },
      });
      if (attempt !== generation) return;
      if (!deps.permission()) { unavailable(); return; }
      const thumbnail = pickSource(sources, String(display.id))?.thumbnail;
      const png = thumbnail && !thumbnail.isEmpty() ? thumbnail.toPNG() : null;
      if (!png?.length) { unavailable(); return; }
      // Arca comes forward only after the selected display has been captured.
      heldUnavailable = false;
      heldCapture = { name: CAPTURE_NAME, bytes: new Uint8Array(png) };
      deps.present();
      deps.send(SCREEN_ASK_CAPTURED);
    } catch {
      if (attempt === generation) unavailable();
    } finally {
      capturing = false;
    }
  }

  return {
    /// (Re)registers the shortcut when the setting says so: at startup and
    /// whenever Settings tries again after a conflict.
    start(): ScreenAskStatus {
      if (enabled) activate(); else deactivate();
      return status();
    },
    async handle(operation: unknown): Promise<ScreenAskStatus> {
      if (operation === "status") return status();
      if (operation === "enable") {
        enabled = true;
        deps.pref.write(true);
        activate();
        return status();
      }
      if (operation === "disable") {
        enabled = false;
        deps.pref.write(false);
        deactivate();
        return status();
      }
      if (operation === "permission-settings") {
        await deps.openPermissionSettings();
        return status();
      }
      throw new Error("Unknown screen-ask operation");
    },
    /// The capture waiting for the renderer, handed over once.
    takeCaptured(): ScreenAskCapture | null {
      const capture = heldCapture;
      heldCapture = null;
      return capture && deps.permission() ? capture : null;
    },
    /// Whether an unavailable notice is waiting for the renderer, handed over once.
    takeUnavailable(): boolean {
      const held = heldUnavailable;
      heldUnavailable = false;
      return held;
    },
    stop(): void { deactivate(); },
  };
}

/// The display holding the pointer; failure must not capture a different one.
export function nearestDisplay(screen: ScreenAskDeps["screen"]): ScreenAskDisplay {
  return screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
}

/// The capture source of that display; desktopCapturer reports one source per
/// screen and `display_id` names the matching one.
export function pickSource(sources: ScreenAskSource[], displayId: string): ScreenAskSource | null {
  return sources.find(source => source.display_id === displayId) ?? null;
}
