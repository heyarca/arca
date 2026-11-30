// The Electron renderer entry: it mounts the shared React UI unchanged, with
// the Harness data wired to the daemon's HTTP API through the main-process
// proxy. The DesktopData surface stays the shared implementation until the
// Electron sign-in flow exists.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "@arca/desktop/src/App";
import { httpHarnessData } from "./httpHarness";
import "@arca/desktop/src/design/fonts.css";
import "@arca/desktop/src/design/tokens.css";
import "@arca/desktop/src/design/base.css";
import "@arca/desktop/src/design/screens.css";
import "@arca/desktop/src/design/content.css";

const root = document.getElementById("root");
if (!root) throw new Error("The application root is missing.");

async function harness() {
  const bridge = window.arca;
  if (!bridge) return undefined;
  try {
    const endpoint = await bridge.harnessEndpoint();
    return endpoint ? httpHarnessData({ baseUrl: endpoint.baseUrl }) : undefined;
  } catch {
    return undefined;
  }
}

const appRoot = createRoot(root);
appRoot.render(
  <StrictMode>
    <App harness={await harness()} />
  </StrictMode>,
);
