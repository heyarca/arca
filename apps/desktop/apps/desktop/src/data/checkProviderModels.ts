import type { ChatProvider, DesktopData } from "./contract";

const checked = new WeakMap<DesktopData, Set<string>>();

// The pin checks the Antigravity binary on startup. Its first explicit model refresh
// opens a disposable ACP session and verifies the account without sending a turn.
export function checkProviderModels(data: DesktopData, providers: ReadonlyArray<Pick<ChatProvider, "id" | "driver" | "state" | "authStatus">>) {
  if (!data.providerAction) return;
  const ids = checked.get(data) ?? new Set<string>();
  checked.set(data, ids);
  for (const p of providers) {
    if (p.driver !== "antigravity" || p.state !== "attention" || p.authStatus !== "unknown" || ids.has(p.id)) continue;
    ids.add(p.id);
    void data.providerAction(p.id, "refresh", { models: true })
      .then(() => window.dispatchEvent(new Event("arca:providers-changed")), () => {});
  }
}
