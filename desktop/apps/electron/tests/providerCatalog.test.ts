import { describe, expect, it } from "vitest";
import { normalizeCatalog, type ProviderCatalog } from "../src/data/providerCatalog";

describe("pinned engine provider catalog", () => {
  it("retains an unknown driver, managed model names and the engine's access mode", () => {
    const base = { instanceId: "work", driver: "extraDriver", displayName: "Work", enabled: true, installed: true,
      auth: { status: "authenticated", type: "customEndpoint" }, status: "ready",
      models: [{ slug: "team/model", name: "Team model", isDefault: true }],
      supportedRuntimeModes: ["auto-accept-edits", "full-access"] } as const;
    const catalog: ProviderCatalog = { defaultRuntimeMode: "full-access", providers: [
      { ...base, models: [...base.models], supportedRuntimeModes: [...base.supportedRuntimeModes] },
      { ...base, instanceId: "offline", availability: "unavailable", models: [], supportedRuntimeModes: [] },
      { ...base, instanceId: "checking", status: "checking", auth: { status: "unknown" }, models: [], supportedRuntimeModes: [] },
      { ...base, instanceId: "signed-out", auth: { status: "unauthenticated" }, models: [], supportedRuntimeModes: [] },
    ] };
    expect(normalizeCatalog(catalog)).toMatchObject([
      { id: "work", available: true, defaultMode: "full-access", models: [{ id: "team/model", isDefault: true }] },
      { id: "offline", available: false, authStatus: "authenticated" },
      { id: "checking", available: false, state: "checking" },
      { id: "signed-out", available: false, state: "signIn", models: [] },
    ]);
  });
});
