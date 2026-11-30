import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { EventEmitter } from "node:events";
import { afterEach, expect, it, vi } from "vitest";

const doubles = vi.hoisted(() => ({
  check: vi.fn(async () => {}),
  feed: vi.fn(),
  nativeCheck: vi.fn(),
  install: vi.fn(),
  insert: vi.fn(),
  message: vi.fn(),
}));
const native = new EventEmitter();
const events = new EventEmitter();
const directory = mkdtempSync(join(tmpdir(), "arca-update-test-"));
vi.mock("electron", () => ({
  app: { isPackaged: true, getPath: () => directory, getLocale: () => "ko", once: vi.fn() },
  autoUpdater: Object.assign(native, { checkForUpdates: doubles.nativeCheck, quitAndInstall: doubles.install }),
  ipcMain: { on: vi.fn() },
  Menu: { getApplicationMenu: () => ({ items: [{ submenu: { insert: doubles.insert } }] }), setApplicationMenu: vi.fn() },
  MenuItem: class { enabled = true; constructor(options: object) { Object.assign(this, options); } },
  dialog: { showMessageBox: doubles.message },
}));
vi.mock("electron-updater", () => ({
  default: { autoUpdater: Object.assign(events, { setFeedURL: doubles.feed, checkForUpdates: doubles.check }) },
}));
afterEach(() => {
  vi.unstubAllEnvs();
  vi.useRealTimers();
  rmSync(directory, { recursive: true, force: true });
});

it("opts in only to HTTPS, checks at launch and six hours, and stages only with an idle reservation", async () => {
  vi.stubEnv("ARCA_UPDATE_URL", undefined);
  const { updateFeed, registerUpdates } = await import("../src/updates");
  expect(updateFeed(directory)).toBeNull();
  writeFileSync(join(directory, "updates.json"), JSON.stringify({ url: "https://example.test/beta/" }));
  expect(updateFeed(directory)).toBe("https://example.test/beta/");
  vi.stubEnv("ARCA_UPDATE_URL", "http://example.test");
  expect(updateFeed(directory)).toBeNull();
  vi.stubEnv("ARCA_UPDATE_URL", "https://example.test/env/");
  const reserve = vi.fn<() => Promise<AbortController | null>>(async () => null);
  vi.useFakeTimers();
  registerUpdates(() => null, reserve);
  await vi.dynamicImportSettled();
  expect(doubles.feed).toHaveBeenCalledWith({ provider: "generic", url: "https://example.test/env/" });
  expect(doubles.check).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(6 * 60 * 60 * 1000);
  expect(doubles.check).toHaveBeenCalledTimes(2);
  expect(events).toMatchObject({ autoDownload: true, autoInstallOnAppQuit: false });
  events.emit("update-downloaded");
  const action = doubles.insert.mock.calls[0]?.[1];
  expect(action.label).toBe("재시작해 업데이트");
  await action.click();
  expect(doubles.nativeCheck).not.toHaveBeenCalled();
  reserve.mockResolvedValue(new AbortController());
  const pending = action.click();
  await Promise.resolve();
  expect(doubles.nativeCheck).toHaveBeenCalledOnce();
  expect(doubles.install).not.toHaveBeenCalled();
  native.emit("update-downloaded");
  await pending;
  expect(doubles.install).toHaveBeenCalledOnce();
});
