// Renderer-side browser surface over the window.arca bridge. The exported
// names mirror the generated Tauri bindings' command names
// (commands.browserOpenUrl) and the events.listen shape, so a future
// shared-interface cleanup moves callers onto the shared bindings without
// renaming.

import type { ArcaBridge, BrowserOpenResult, BrowserWindowEvent } from "./bridge";

type ArcaBrowserBridge = Pick<ArcaBridge, "browserOpenUrl" | "onBrowserEvent">;

function bridge(): ArcaBrowserBridge {
  const resolved = typeof window !== "undefined" ? window.arca : undefined;
  if (resolved === undefined) {
    throw new Error("the Electron preload did not install the window.arca bridge");
  }
  return resolved;
}

/// The Tauri browser command name, over the bridge.
export const commands = {
  browserOpenUrl: (url: string): Promise<BrowserOpenResult> => bridge().browserOpenUrl(url),
};

/// Browser window events (opened / navigated / focused / closed); the
/// returned function unsubscribes.
export function onBrowserEvent(listener: (event: BrowserWindowEvent) => void): () => void {
  return bridge().onBrowserEvent(listener);
}
