// Context bridge of the Arca shell: the app info, the proxied Harness
// endpoint, the OS page opener, and the opaque sign-in record storage. No
// credential and no Node.js API crosses the isolation boundary.

import { contextBridge, ipcRenderer } from "electron";
import type { IpcRendererEvent } from "electron";
import type { ArcaBridge, BrowserWindowEvent } from "./bridge";

contextBridge.exposeInMainWorld(
  "arca",
  {
    speak: (text, language) => ipcRenderer.invoke("arca:talk-speak", text, language),
    stopVoice: () => ipcRenderer.invoke("arca:talk-stop"),
    onSpeaking: (listener) => {
      const forward = () => listener();
      ipcRenderer.on("arca:talk-speaking", forward);
      return () => ipcRenderer.removeListener("arca:talk-speaking", forward);
    },
    deviceRequest: (operation, token) => ipcRenderer.invoke("arca:device-request", operation, token),
    loginInTerminal: (driver) => ipcRenderer.invoke("arca:provider-login", driver),
    focusApp: () => ipcRenderer.invoke("arca:focus-app"),
    appInfo: () => ipcRenderer.invoke("arca:app-info"),
    harnessEndpoint: () => ipcRenderer.invoke("arca:harness-endpoint"),
    openExternal: (url: string) => ipcRenderer.invoke("arca:open-external", url),
    loadSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:load"),
    saveSignInRecord: (record: string) => ipcRenderer.invoke("arca:sign-in-record:save", record),
    deleteSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:delete"),
    pickFolder: () => ipcRenderer.invoke("arca:pick-folder"),
    revealPath: (threadId: string) => ipcRenderer.invoke("arca:reveal-path", threadId),
    shareText: (text: string) => ipcRenderer.invoke("arca:share-text", text),
    browserOpenUrl: (url: string) => ipcRenderer.invoke("arca:browser-open", url),
    onBrowserEvent: (listener: (event: BrowserWindowEvent) => void) => {
      const forward = (_event: IpcRendererEvent, payload: BrowserWindowEvent): void =>
        listener(payload);
      ipcRenderer.on("arca:browser-event", forward);
      return () => ipcRenderer.removeListener("arca:browser-event", forward);
    },
    onLinked: (listener: () => void) => {
      const forward = (): void => listener();
      ipcRenderer.on("arca:linked", forward);
      return () => ipcRenderer.removeListener("arca:linked", forward);
    },
  } satisfies ArcaBridge,
);

// Keep the native update menu in the language selected in Arca.
globalThis.window?.addEventListener("DOMContentLoaded", () => {
  const root = document.documentElement;
  const sync = () => ipcRenderer.send("arca:update-language", root.lang);
  new MutationObserver(sync).observe(root, { attributes: true, attributeFilter: ["lang"] });
  sync();
});
