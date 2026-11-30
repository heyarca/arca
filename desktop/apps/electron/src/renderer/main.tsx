// The Electron renderer entry: it mounts the shared React UI unchanged. The
// startup sequence awaits the Electron data stack (the config resolution
// crosses IPC to get the proxy base URL) before the first render, so every
// screen mounts against the HTTP-backed implementations. Outside Electron -
// for example a plain `vite dev` browser session - there is no bridge and the
// shared Tauri defaults stay in place.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "@arca/desktop/src/App";
import { createElectronRuntime, isElectronRuntime, type ElectronRuntime } from "../data/adapter";
import "@arca/desktop/src/design/fonts.css";
import "@arca/desktop/src/design/tokens.css";
import "@arca/desktop/src/design/base.css";
import "@arca/desktop/src/design/screens.css";
import "@arca/desktop/src/design/content.css";

const root = document.getElementById("root");
if (!root) throw new Error("The application root is missing.");

let electron: ElectronRuntime | undefined;
if (isElectronRuntime() && window.arca) {
  electron = await createElectronRuntime();
}

const appRoot = createRoot(root);
appRoot.render(
  <StrictMode>
    <App data={electron?.data} harness={electron?.harness} recording={electron?.recording} />
  </StrictMode>,
);
