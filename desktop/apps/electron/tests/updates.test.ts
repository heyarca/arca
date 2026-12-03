import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
  app: { isPackaged: true, getPath: () => directory, getLocale: () => "ko", getVersion: () => "0.1.0", once: vi.fn() },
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
  // Without a choice, Arca follows its own GitHub releases.
  expect(updateFeed(directory)).toBe("https://github.com/heyarca/arca-app/releases/latest/download/");
  writeFileSync(join(directory, "updates.json"), JSON.stringify({ url: "https://example.test/beta/" }));
  expect(updateFeed(directory)).toBe("https://example.test/beta/");
  vi.stubEnv("ARCA_UPDATE_URL", "http://example.test");
  // A feed that is not HTTPS turns updates off; it never falls back to the default.
  expect(updateFeed(directory)).toBeNull();
  writeFileSync(join(directory, "updates.json"), "not json");
  vi.stubEnv("ARCA_UPDATE_URL", undefined);
  expect(updateFeed(directory)).toBeNull();
  writeFileSync(join(directory, "updates.json"), JSON.stringify({ url: "https://example.test/beta/" }));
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

it("reports its state to Settings, checks on request and stops checking by itself when turned off", async () => {
  mkdirSync(directory, { recursive: true });
  vi.stubEnv("ARCA_UPDATE_URL", "https://example.test/feed/");
  doubles.check.mockClear();
  const { registerUpdates, autoUpdates } = await import("../src/updates");
  vi.useFakeTimers();
  const control = registerUpdates(() => null, async () => null);
  await vi.dynamicImportSettled();
  expect(control.status()).toMatchObject({ version: "0.1.0", feed: true, auto: true });
  expect(doubles.check).toHaveBeenCalledTimes(1);
  events.emit("update-not-available");
  expect(control.status().state).toBe("latest");
  expect(control.setAuto(false).auto).toBe(false);
  expect(readFileSync(join(directory, "updates-auto"), "utf8")).toBe("off");
  expect(autoUpdates(directory)).toBe(false);
  await vi.advanceTimersByTimeAsync(6 * 60 * 60 * 1000);
  expect(doubles.check).toHaveBeenCalledTimes(1);
  const checked = await control.check();
  expect(doubles.check).toHaveBeenCalledTimes(2);
  expect(checked.checkedAt).not.toBeNull();
  events.emit("error");
  expect(control.status().state).toBe("error");
});
