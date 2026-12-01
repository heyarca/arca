import { app, ipcMain, Menu, MenuItem, powerMonitor, shell, systemPreferences } from "electron";
import type { BrowserWindow, IpcMainInvokeEvent } from "electron";
import { execFile } from "node:child_process";
import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { SnapshotStatus } from "../../desktop/src/data/snapshots";
import { captureLoop, isCaptureAllowed, parseSample } from "./snapshotCapture";
import { intervalSeconds, snapshotDay, snapshotStore } from "./snapshotStore";

type Mode = SnapshotStatus["mode"];
type Prefs = Pick<SnapshotStatus, "mode" | "excludes">;
const channel = "arca:screen-snapshots";

function modeOf(value: unknown): Mode {
  if (value === "off" || value === "on" || value === "paused") return value;
  throw new Error("Invalid snapshot mode");
}

function strings(value: unknown, limit: number): string[] {
  if (!Array.isArray(value) || value.length > limit ||
      !value.every((item: unknown): item is string => typeof item === "string" && item.length <= 200)) {
    throw new Error("Invalid snapshot list");
  }
  return [...new Set(value.map(item => item.trim()).filter(Boolean))];
}

function readPrefs(file: string): Prefs {
  try {
    const value: unknown = JSON.parse(readFileSync(file, "utf8"));
    if (value && typeof value === "object" && "mode" in value && "excludes" in value) {
      return { mode: modeOf(value.mode), excludes: strings(value.excludes, 100) };
    }
  } catch { /* fail closed */ }
  return { mode: "off", excludes: [] };
}

export function registerScreenSnapshots(window: () => BrowserWindow | null, trusted: (event: IpcMainInvokeEvent) => void) {
  const helper = app.isPackaged ? join(process.resourcesPath, "screen-snapshot")
    : join(app.getAppPath(), "dist/electron/screen-snapshot");
  const available = () => process.platform === "darwin" && existsSync(helper);
  const directory = app.getPath("userData");
  const prefFile = join(directory, "screen-snapshots.json");
  const store = snapshotStore(join(directory, "screen-snapshots.sqlite"));
  let prefs = readPrefs(prefFile);
  let suspended = false;
  let locked = false;
  let korean = false;
  let menuItem: MenuItem | undefined;
  let timer: ReturnType<typeof setInterval> | undefined;
  let permissionPending = false;
  let prunedDay = "";
  let stopped = false;

  const permission = () => systemPreferences.getMediaAccessStatus("screen") === "granted";
  const status = (): SnapshotStatus => ({ ...prefs, permission: permission() ? "granted" : "required", bytes: store.bytes() });

  function run(args: string[], input: string, signal?: AbortSignal) {
    return new Promise<string>((resolve, reject) => {
      const child = execFile(helper, args, { signal, maxBuffer: 8192, timeout: args.length ? 120_000 : 12_000 },
        (error, stdout) => error ? reject(new Error("Screen snapshot helper failed")) : resolve(stdout.trim()));
      child.stdin?.on("error", () => {});
      child.stdin?.end(input);
    });
  }

  const loop = captureLoop({
    canCapture: () => isCaptureAllowed({
      mode: prefs.mode, locked, suspended, idleSeconds: powerMonitor.getSystemIdleTime(),
    }) && permission(),
    capture: async (previous, signal) => parseSample(await run([], JSON.stringify({
      excludes: prefs.excludes.map(value => value.toLowerCase()), previous,
    }), signal)),
    record: (at, sample, text) => {
      prune(at);
      store.record(at, sample, text);
      notify();
    },
    failed: () => console.warn("[arca] screen snapshot could not be processed"),
    now: () => new Date(),
  });

  function prune(now = new Date()) {
    const day = snapshotDay(now);
    if (day === prunedDay) return;
    store.prune(now);
    prunedDay = day;
  }

  function notify() {
    const target = window()?.webContents;
    if (target && !target.isDestroyed()) target.send(channel + ":changed");
  }

  function refreshMenu() {
    const menu = Menu.getApplicationMenu();
    const appMenu = menu?.items[0]?.submenu;
    if (!menu || !appMenu || !available()) return;
    const pausing = prefs.mode === "on";
    const label = korean ? (pausing ? "화면 스냅샷 일시 정지" : "화면 스냅샷 재개")
      : (pausing ? "Pause Screen Snapshots" : "Resume Screen Snapshots");
    if (!menuItem) {
      menuItem = new MenuItem({ label, click: () => {
        if (prefs.mode === "off") return;
        try { save({ ...prefs, mode: prefs.mode === "on" ? "paused" : "on" }); }
        catch { console.warn("[arca] screen snapshot preferences could not be saved"); }
      } });
      appMenu.insert(1, menuItem);
    }
    menuItem.label = label;
    menuItem.enabled = prefs.mode !== "off" && (pausing || permission());
    menuItem.visible = prefs.mode !== "off";
    Menu.setApplicationMenu(menu);
  }

  function schedule() {
    clearInterval(timer);
    timer = !stopped && prefs.mode === "on" ? setInterval(() => void loop.tick(), intervalSeconds * 1000) : undefined;
    timer?.unref();
  }

  function save(next: Prefs) {
    writeFileSync(prefFile + ".tmp", JSON.stringify(next), { mode: 0o600 });
    renameSync(prefFile + ".tmp", prefFile);
    prefs = next;
    loop.reset();
    schedule();
    refreshMenu();
    notify();
    return status();
  }

  ipcMain.handle(channel, async (event, operation: unknown, value?: unknown) => {
    trusted(event);
    if (operation === "status") {
      if (!available()) return null;
      prune();
      return status();
    }
    if (!available()) throw new Error("Screen snapshots unavailable");
    switch (operation) {
      case "enable": {
        if (prefs.mode !== "off" || permissionPending) return status();
        permissionPending = true;
        try {
          // Screen Recording is requested only by the consent button.
          const allowed = permission() || await run(["request"], "") === "granted";
          if (!stopped && allowed && permission()) return save({ ...prefs, mode: "on" });
          notify();
          return status();
        } finally {
          permissionPending = false;
        }
      }
      case "mode": {
        const mode = modeOf(value);
        if (prefs.mode === "off" && mode !== "off") throw new Error("Consent is required");
        return save({ ...prefs, mode });
      }
      case "excludes": return save({ ...prefs, excludes: strings(value, 100) });
      case "permission-settings":
        await shell.openExternal("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
        return;
      case "delete":
        if (prefs.mode === "on") save({ ...prefs, mode: "paused" });
        else loop.reset();
        store.deleteAll();
        notify();
        return status();
      case "days": return store.days(new Date(), strings(value, 500));
      default: throw new Error("Unknown screen snapshot operation");
    }
  });

  if (!available()) return;
  korean = app.getLocale().startsWith("ko");
  const changePower = () => loop.reset();
  powerMonitor.on("lock-screen", () => { locked = true; changePower(); });
  powerMonitor.on("unlock-screen", () => { locked = false; changePower(); });
  powerMonitor.on("suspend", () => { suspended = true; changePower(); });
  powerMonitor.on("resume", () => { suspended = false; changePower(); });
  ipcMain.on("arca:update-language", (event, lang: unknown) => {
    const target = window()?.webContents;
    if (!target || target !== event.sender || target.mainFrame !== event.senderFrame || (lang !== "ko" && lang !== "en")) return;
    korean = lang === "ko";
    refreshMenu();
  });
  app.on("browser-window-focus", () => { refreshMenu(); notify(); });
  app.once("before-quit", () => {
    stopped = true;
    clearInterval(timer);
    clearInterval(retention);
    loop.reset();
    store.close();
  });
  const maintenance = () => {
    try {
      if (prunedDay !== snapshotDay(new Date())) { prune(); notify(); }
    } catch { console.warn("[arca] screen snapshot retention could not run"); }
  };
  maintenance();
  const retention = setInterval(maintenance, 60 * 60 * 1000);
  retention.unref();
  refreshMenu();
  schedule();
}
