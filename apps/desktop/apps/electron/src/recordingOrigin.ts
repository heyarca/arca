import type { BrowserWindow } from "electron";
import { memoryMethods } from "./cloudMemoryRoutes";

/** File renderers may omit Origin. Only the packaged main frame may supply the private
 * window marker for memory requests, and the proxy strips it before forwarding. */
export function bindRecordingOrigin(window: BrowserWindow, documentURL: string, proxyURL: () => string | undefined) {
  const contents = window.webContents;
  contents.session.webRequest.onBeforeSendHeaders({ urls: ["http://127.0.0.1/*"] }, (request, done) => {
    const headers = request.requestHeaders;
    const base = proxyURL();
    const path = base && request.url.startsWith(base + "/") ? request.url.slice(base.length) : "";
    const memory = memoryMethods(path);
    if (memory) {
      for (const name of Object.keys(headers)) if (name.toLowerCase() === "x-arca-window") delete headers[name];
    }
    if (base && !contents.isDestroyed() && request.webContentsId === contents.id
        && request.frame === contents.mainFrame && request.frame.url === documentURL
        && (memory || (request.method === "GET" || request.method === "HEAD")
          && /^\/v3\/meetings\/[a-f0-9-]{36}\/audio(?:\.wav)?$/.test(path))) {
      if (memory) headers["X-Arca-Window"] = "1";
      if (!Object.keys(headers).some(key => key.toLowerCase() === "origin")) headers.Origin = "null";
    }
    done({ requestHeaders: headers });
  });
}
