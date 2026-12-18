import type { BrowserWindow } from "electron";

/** Electron file renderers can omit Origin on CORS media reads. Supply the opaque origin only
 * for the actual app document, its own main frame, and this private proxy's recording URLs. */
export function bindRecordingOrigin(window: BrowserWindow, documentURL: string, proxyURL: () => string | undefined) {
  const contents = window.webContents;
  contents.session.webRequest.onBeforeSendHeaders({ urls: ["http://127.0.0.1/*"] }, (request, done) => {
    const headers = request.requestHeaders;
    const base = proxyURL();
    if (base && !contents.isDestroyed() && request.webContentsId === contents.id
        && request.frame === contents.mainFrame && request.frame.url === documentURL
        && (request.method === "GET" || request.method === "HEAD")
        && request.url.startsWith(base + "/") && /^\/v3\/meetings\/[a-f0-9-]{36}\/audio(?:\.wav)?$/.test(request.url.slice(base.length))
        && !Object.keys(headers).some(key => key.toLowerCase() === "origin")) {
      headers.Origin = "null";
    }
    done({ requestHeaders: headers });
  });
}
