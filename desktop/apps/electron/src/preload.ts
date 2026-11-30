// Context bridge of the Arca shell. The renderer gets the app info and the
// proxied Harness endpoint - nothing else crosses the isolation boundary, and
// no Node.js API is exposed.

import { contextBridge, ipcRenderer } from "electron";
import type { ArcaBridge } from "./bridge";

contextBridge.exposeInMainWorld(
  "arca",
  {
    appInfo: () => ipcRenderer.invoke("arca:app-info"),
    harnessEndpoint: () => ipcRenderer.invoke("arca:harness-endpoint"),
  } satisfies ArcaBridge,
);
