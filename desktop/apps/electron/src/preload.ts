// Context bridge of the Arca shell: the app info, the proxied Harness
// endpoint, the OS page opener, and the opaque sign-in record storage. No
// credential and no Node.js API crosses the isolation boundary.

import { contextBridge, ipcRenderer } from "electron";
import type { ArcaBridge } from "./bridge";

contextBridge.exposeInMainWorld(
  "arca",
  {
    appInfo: () => ipcRenderer.invoke("arca:app-info"),
    harnessEndpoint: () => ipcRenderer.invoke("arca:harness-endpoint"),
    openExternal: (url: string) => ipcRenderer.invoke("arca:open-external", url),
    loadSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:load"),
    saveSignInRecord: (record: string) => ipcRenderer.invoke("arca:sign-in-record:save", record),
    deleteSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:delete"),
  } satisfies ArcaBridge,
);
