import { EventEmitter } from "node:events";
import { beforeEach, expect, it, vi } from "vitest";
import type { BrowserWindow, WebContents } from "electron";
import { guardPreviewGuest, guardPreviewWindow, previewPartition } from "../src/devPreview";
import { previewUrl } from "../../desktop/src/components/previewUrl";

const { openExternal, isolated } = vi.hoisted(() => ({
  openExternal: vi.fn(async () => {}),
  isolated: { setPermissionRequestHandler: vi.fn(), setPermissionCheckHandler: vi.fn(), webRequest: { onBeforeRequest: vi.fn() } },
}));
vi.mock("electron", () => ({ shell: { openExternal }, session: { fromPartition: () => isolated } }));
beforeEach(() => vi.clearAllMocks());

it("attaches only an isolated local guest with locked preferences", () => {
  const contents = new EventEmitter();
  guardPreviewWindow({ webContents: contents } as unknown as BrowserWindow);
  const preventDefault = vi.fn();
  const prefs = { preload: "/unsafe", nodeIntegration: true };
  const params = { src: "http://localhost:3000", partition: previewPartition };
  contents.emit("will-attach-webview", { preventDefault }, prefs, params);
  expect(preventDefault).not.toHaveBeenCalled();
  expect(prefs).not.toHaveProperty("preload");
  expect(prefs).toMatchObject({ sandbox: true, contextIsolation: true, webSecurity: true, nodeIntegration: false, webviewTag: false });
  for (const extra of [{ src: "http://localhost.example/" }, { partition: "persist:default" }, { preload: "/some/file" }]) {
    contents.emit("will-attach-webview", { preventDefault }, {}, { ...params, ...extra });
  }
  expect(preventDefault).toHaveBeenCalledTimes(3);
  expect(isolated.setPermissionCheckHandler.mock.calls[0]![0]()).toBe(false);
  const check = isolated.webRequest.onBeforeRequest.mock.calls[0]![0];
  const done = vi.fn();
  check({ resourceType: "mainFrame", url: "https://elsewhere.test/" }, done);
  expect(done).toHaveBeenCalledWith({ cancel: true });
});

it("keeps external navigations, redirects and popups out of the guest and the system browser", () => {
  const guest = Object.assign(new EventEmitter(), { setWindowOpenHandler: vi.fn(), loadURL: vi.fn(async () => {}) });
  guardPreviewGuest(guest as unknown as WebContents);
  const preventDefault = vi.fn();
  const event = { preventDefault, isMainFrame: true, url: "http://127.0.0.1:8080/path" };
  guest.emit("will-frame-navigate", event);
  expect(preventDefault).not.toHaveBeenCalled();
  for (const url of ["file:///tmp/example", "javascript:alert(1)", "http://localhost.test"]) expect(previewUrl(url)).toBeNull();
  guest.emit("will-frame-navigate", { ...event, url: "file:///tmp/example" });
  guest.emit("will-frame-navigate", { ...event, url: "https://example.test/child", isMainFrame: false });
  guest.emit("will-redirect", { ...event, url: "https://example.test/docs" });
  guest.emit("will-frame-navigate", { ...event, url: "https://example.test/docs" });
  expect(preventDefault).toHaveBeenCalledTimes(4);
  const popup = guest.setWindowOpenHandler.mock.calls[0]![0];
  expect(popup({ url: "https://example.test/docs" })).toEqual({ action: "deny" });
  expect(openExternal).not.toHaveBeenCalled();
  expect(guest.loadURL).not.toHaveBeenCalled();
  expect(popup({ url: "https://localhost:4010/" })).toEqual({ action: "deny" });
  expect(guest.loadURL).toHaveBeenCalledExactlyOnceWith("https://localhost:4010/");
});
