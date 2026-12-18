import { expect, it, vi } from "vitest";
import type { BrowserWindow, OnBeforeSendHeadersListenerDetails } from "electron";
import { bindRecordingOrigin } from "./recordingOrigin";

it("normalizes missing media origins for the packaged main frame only", () => {
  const documentURL = "file:///bundle/renderer/index.html", base = "http://127.0.0.1:42/scoped";
  const frame = { url: documentURL }, onBeforeSendHeaders = vi.fn();
  bindRecordingOrigin({ webContents: { id: 7, mainFrame: frame, isDestroyed: () => false,
    session: { webRequest: { onBeforeSendHeaders } } } } as unknown as BrowserWindow, documentURL, () => base);
  const [, listener] = onBeforeSendHeaders.mock.calls[0]!;
  const url = base + "/v3/meetings/1cd853eb-e993-4e83-82df-3145afccb683/audio";
  const request = (overrides = {}) => {
    const done = vi.fn(); listener({ method: "GET", url, webContentsId: 7, frame, requestHeaders: {}, ...overrides } as OnBeforeSendHeadersListenerDetails, done);
    return done.mock.calls[0]![0].requestHeaders;
  };
  expect(request()).toEqual({ Origin: "null" });
  expect(request({ url: url + ".wav", requestHeaders: { Range: "bytes=0-1" } })).toEqual({ Range: "bytes=0-1", Origin: "null" });
  expect(request({ webContentsId: 8 })).toEqual({});
  expect(request({ frame: { url: documentURL } })).toEqual({});
  expect(request({ method: "POST" })).toEqual({});
  expect(request({ url: url.replace("/scoped/", "/other/") })).toEqual({});
  expect(request({ requestHeaders: { origin: "https://example.test" } })).toEqual({ origin: "https://example.test" });
  frame.url = "file:///other.html";
  expect(request()).toEqual({});
});
