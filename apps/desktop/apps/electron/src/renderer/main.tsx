// The Electron renderer entry: it mounts the shared React UI unchanged. The
// startup sequence awaits the Electron data stack (the config resolution
// crosses IPC to get the proxy base URL) before the first render, so every
// screen mounts against the HTTP-backed implementations. Outside Electron -
// for example a plain `vite dev` browser session - there is no bridge and the
// shared Tauri defaults stay in place.

import { StrictMode, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { App } from "@arca/desktop/src/App";
import { createElectronRuntime, isElectronRuntime, type ElectronRuntime } from "../data/adapter";
import "@arca/desktop/src/design/fonts.css";
import "@arca/desktop/src/design/tokens.css";
import "@arca/desktop/src/design/base.css";
import "@arca/desktop/src/design/screens.css";
import "@arca/desktop/src/design/content.css";
import "./shell.css";

const root = document.getElementById("root");
if (!root) throw new Error("The application root is missing.");

let electron: ElectronRuntime | undefined;
if (isElectronRuntime() && window.arca) {
  electron = await createElectronRuntime();
}

const bootHome = document.getElementById("boot-home");
function StartupHome() {
  useLayoutEffect(() => {
    const previous = bootHome?.querySelector("textarea");
    const current = root?.querySelector("textarea");
    if (previous && current) {
      current.value = previous.value;
      current.dispatchEvent(new Event("input", { bubbles: true }));
      if (document.activeElement === previous) {
        current.focus();
        current.setSelectionRange(previous.selectionStart, previous.selectionEnd);
      }
    }
    bootHome?.remove();
  }, []);
  return <App data={electron?.data} harness={electron?.harness} recording={electron?.recording} />;
}

const appRoot = createRoot(root);
appRoot.render(
  <StrictMode>
    <StartupHome />
  </StrictMode>,
);
