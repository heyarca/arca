import { app, autoUpdater as squirrel, dialog, ipcMain, Menu, MenuItem, type BrowserWindow } from "electron";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { UpdateStatus } from "../../desktop/src/data/admin";

/** Arca's own releases: the latest GitHub release carries `latest-mac.yml` and the ZIP. */
export const DEFAULT_UPDATE_FEED = "https://github.com/heyarca/arca-app/releases/latest/download/";

/** The feed to check: ARCA_UPDATE_URL, else `updates.json`, else the releases above. A feed that is not plain HTTPS turns updates off. */
export function updateFeed(userData: string): string | null {
  let value: unknown;
  try {
    value = process.env.ARCA_UPDATE_URL ?? JSON.parse(readFileSync(join(userData, "updates.json"), "utf8")).url;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") return null;
    value = DEFAULT_UPDATE_FEED;
  }
  try {
    if (typeof value !== "string") return null;
    const url = new URL(value);
    return url.protocol === "https:" && !url.username && !url.password ? url.href : null;
  } catch {
    return null;
  }
}

const autoFile = (userData: string) => join(userData, "updates-auto");
/** Whether Arca looks for updates by itself; a person can turn it off and still check by hand. */
export function autoUpdates(userData: string): boolean {
  try { return readFileSync(autoFile(userData), "utf8") !== "off"; } catch { return true; }
}

// Squirrel validates and stages the ZIP served by electron-updater. With
// autoInstallOnAppQuit disabled the native check starts only on a menu click.
function stageNativeUpdate(): Promise<void> {
  return new Promise((resolve, reject) => {
    const ready = () => { cleanup(); resolve(); };
    const failed = () => { cleanup(); reject(new Error("native update staging failed")); };
    const timer = setTimeout(failed, 120_000);
    function cleanup() {
      clearTimeout(timer);
      squirrel.off("update-downloaded", ready);
      squirrel.off("error", failed);
    }
    squirrel.once("update-downloaded", ready);
    squirrel.once("error", failed);
    try { squirrel.checkForUpdates(); } catch { failed(); }
  });
}

export type UpdateControl = {
  status(): UpdateStatus;
  check(): Promise<UpdateStatus>;
  setAuto(value: boolean): UpdateStatus;
};

export function registerUpdates(window: () => BrowserWindow | null, reserve: () => Promise<AbortController | null>): UpdateControl {
  const userData = app.getPath("userData");
  const url = app.isPackaged ? updateFeed(userData) : null;
  const status: UpdateStatus = { version: app.getVersion(), feed: Boolean(url), auto: autoUpdates(userData), state: "idle", checkedAt: null };
  let checkNow: () => Promise<void> = async () => {};
  const control: UpdateControl = {
    status: () => ({ ...status }),
    async check() { await checkNow(); return { ...status }; },
    setAuto(value) {
      status.auto = value;
      try { writeFileSync(autoFile(userData), value ? "on" : "off", { mode: 0o600 }); } catch { /* the choice lasts until quit */ }
      return { ...status };
    },
  };
  if (!url) return control;
  let korean = app.getLocale().startsWith("ko");
  let item: MenuItem | undefined;
  const label = () => korean ? "재시작해 업데이트" : "Restart to update";
  ipcMain.on("arca:update-language", (event, lang) => {
    const main = window()?.webContents;
    if (!main || main !== event.sender || main.mainFrame !== event.senderFrame || (lang !== "ko" && lang !== "en")) return;
    korean = lang === "ko";
    if (item) item.label = label();
  });

  async function restart() {
    if (!item?.enabled) return;
    item.enabled = false;
    let reservation: AbortController | null = null;
    try {
      reservation = await reserve();
      if (!reservation) {
        await dialog.showMessageBox({ message: korean ? "진행 중인 작업을 마친 후 다시 시도해 주세요." : "Try again when the agent is idle." });
        return;
      }
      await stageNativeUpdate();
      squirrel.quitAndInstall();
      reservation = null; // the daemon exits with the reservation held
    } catch {
      await dialog.showMessageBox({ message: korean ? "업데이트를 설치하지 못했습니다." : "The update could not be installed." });
    } finally {
      reservation?.abort();
      item.enabled = true;
    }
  }
  void import("electron-updater").then(({ default: updates }) => {
    const updater = updates.autoUpdater;
    updater.logger = null;
    updater.autoInstallOnAppQuit = false;
    updater.disableDifferentialDownload = true; // the feed contains complete ZIPs
    updater.autoDownload = true;
    updater.setFeedURL({ provider: "generic", url });
    updater.on("error", () => { status.state = "error"; console.warn("[arca] update check or download failed"); });
    updater.on("update-available", () => { status.state = "checking"; });
    updater.on("update-not-available", () => { status.state = "latest"; });
    updater.on("update-downloaded", () => {
      status.state = "downloaded";
      const menu = Menu.getApplicationMenu();
      const appMenu = menu?.items[0]?.submenu;
      if (item || !menu || !appMenu) return;
      item = new MenuItem({ label: label(), click: restart });
      appMenu.insert(1, item);
      Menu.setApplicationMenu(menu);
    });
    const check = async () => {
      if (item) return;
      status.state = "checking";
      status.checkedAt = Date.now();
      await updater.checkForUpdates().catch(() => { status.state = "error"; });
    };
    checkNow = check;
    if (status.auto) void check();
    // Turning updates off in Settings also stops the six-hourly check.
    const timer = setInterval(() => { if (status.auto) void check(); }, 6 * 60 * 60 * 1000);
    timer.unref();
    app.once("will-quit", () => clearInterval(timer));
  }).catch(() => console.warn("[arca] updater unavailable"));
  return control;
}
