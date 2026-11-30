// The shared Browser screen's data face over the Electron bridge: the same
// BrowserData interface as the Tauri app, unwrapping the typedError envelope
// so the shared browserIssue mapping sees the same { kind } error objects.

import type { BrowserData } from "../../../desktop/src/data/browser";
import type { ArcaBridge } from "../bridge";
import { commands as browserCommands } from "../browser";

export interface ElectronBrowserOptions {
  /// The bridge face behind the Tauri-named commands; defaults to the
  /// preload surface, tests inject a fake.
  browser?: Pick<ArcaBridge, "browserOpenUrl">;
}

export function electronBrowserData(options: ElectronBrowserOptions = {}): BrowserData {
  const browser = options.browser ?? browserCommands;
  return {
    openUrl: async (url) => {
      const result = await browser.browserOpenUrl(url);
      if (result.status === "error") throw result.error;
    },
  };
}
