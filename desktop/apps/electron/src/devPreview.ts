import { session, shell, type BrowserWindow, type WebContents } from "electron";
import { previewUrl } from "../../desktop/src/components/previewUrl";
import { isExternalLink } from "./externalLinks";

export const previewPartition = "arca-dev-preview";

function external(url: string) {
  if (/^https?:\/\//i.test(url) && isExternalLink(url)) void shell.openExternal(url).catch(() => {});
}

export function guardPreviewGuest(guest: WebContents) {
  const navigate = (event: { url: string; isMainFrame: boolean; preventDefault(): void }) => {
    if (previewUrl(event.url)) return;
    event.preventDefault();
    if (event.isMainFrame) external(event.url);
  };
  guest.on("will-frame-navigate", navigate);
  guest.on("will-redirect", navigate);
  guest.setWindowOpenHandler(({ url }) => {
    if (previewUrl(url)) void guest.loadURL(url).catch(() => {});
    else external(url);
    return { action: "deny" };
  });
}

/** Only this in-memory partition can host previews. The shell's preload never reaches a guest. */
export function guardPreviewWindow(window: BrowserWindow) {
  window.webContents.on("will-attach-webview", (event, prefs, params) => {
    if (params.partition !== previewPartition || !previewUrl(params.src) || params.preload || params.webpreferences ||
        params.allowpopups || params.nodeintegration || params.disablewebsecurity) {
      event.preventDefault();
      return;
    }
    delete prefs.preload;
    Object.assign(prefs, { nodeIntegration: false, nodeIntegrationInSubFrames: false, nodeIntegrationInWorker: false,
      contextIsolation: true, sandbox: true, webSecurity: true, webviewTag: false, allowRunningInsecureContent: false });
    const isolated = session.fromPartition(previewPartition);
    isolated.setPermissionRequestHandler((_contents, _permission, allow) => allow(false));
    isolated.setPermissionCheckHandler(() => false);
    // Also cover programmatic guest loads and frame redirects at the network boundary.
    isolated.webRequest.onBeforeRequest((details, done) => {
      const frame = details.resourceType === "mainFrame" || details.resourceType === "subFrame";
      done({ cancel: frame && !previewUrl(details.url) });
    });
  });
  window.webContents.on("did-attach-webview", (_event, guest) => guardPreviewGuest(guest));
}
