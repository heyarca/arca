import { app, autoUpdater as squirrel, dialog, ipcMain, Menu, MenuItem, type BrowserWindow } from "electron";
import { readFileSync } from "node:fs";
import { join } from "node:path";

export function updateFeed(userData: string): string | null {
  try {
    const value: unknown = process.env.ARCA_UPDATE_URL ??
      JSON.parse(readFileSync(join(userData, "updates.json"), "utf8")).url;
    if (typeof value !== "string") return null;
    const url = new URL(value);
    return url.protocol === "https:" && !url.username && !url.password ? url.href : null;
  } catch {
    return null;
  }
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

export function registerUpdates(window: () => BrowserWindow | null, reserve: () => Promise<AbortController | null>) {
  if (!app.isPackaged) return;
  const url = updateFeed(app.getPath("userData"));
  if (!url) return;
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
    updater.on("error", () => console.warn("[arca] update check or download failed"));
    updater.on("update-downloaded", () => {
      const menu = Menu.getApplicationMenu();
      const appMenu = menu?.items[0]?.submenu;
      if (item || !menu || !appMenu) return;
      item = new MenuItem({ label: label(), click: restart });
      appMenu.insert(1, item);
      Menu.setApplicationMenu(menu);
    });
    const check = () => {
      if (!item) void updater.checkForUpdates().catch(() => {});
    };
    check();
    const timer = setInterval(check, 6 * 60 * 60 * 1000);
    timer.unref();
    app.once("will-quit", () => clearInterval(timer));
  }).catch(() => console.warn("[arca] updater unavailable"));
}
