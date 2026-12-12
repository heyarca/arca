import { describe, expect, it } from "vitest";
import { normalizeCatalog, type ProviderCatalog } from "../src/data/providerCatalog";

describe("pinned engine provider catalog", () => {
  it("marks a custom Claude server while keeping it available for chat", () => {
    const common = { instanceId: "claude", driver: "claudeAgent", enabled: true, installed: true,
      status: "ready", models: [] };
    const catalog: ProviderCatalog = { defaultRuntimeMode: "full-access", providers: [
      { ...common, auth: { status: "authenticated", claudeSubscriptionRoute: "customServer" } },
      { ...common, auth: { status: "authenticated", claudeSubscriptionRoute: "subscription" } },
      { ...common, auth: { status: "authenticated", type: "customEndpoint" } },
      { ...common, driver: "other", auth: { status: "authenticated", type: "customEndpoint" } },
    ] };
    expect(normalizeCatalog(catalog).map(p => [p.customClaudeServer, p.available]))
      .toEqual([[true, true], [false, true], [true, true], [false, true]]);
  });
  it("projects meeting gateway eligibility rather than inferring it from subscription labels", () => {
    const common = { instanceId: "codex", driver: "codex", enabled: true, installed: true, status: "ready",
      auth: { status: "authenticated" as const }, subscription: true };
    const local = { slug: "gpt-fixture", name: "GPT · Subscription", meetingGateway: true };
    const native = { slug: "gpt-fixture", name: "GPT · Subscription" };
    const rows = normalizeCatalog({ defaultRuntimeMode: "auto", providers: [
      { ...common, meetingGateway: true, meetingSubscription: false, models: [local, { ...local, meetingGateway: false }] },
      { ...common, meetingGateway: false, meetingSubscription: true, models: [native] },
      { ...common, models: [native] },
    ] });
    expect(rows.map(p => [p.meetingGateway, p.meetingSubscription, p.models.map(m => m.meetingGateway)]))
      .toEqual([[true, false, [true, false]], [false, true, [undefined]], [undefined, undefined, [undefined]]]);
  });
  it("forwards validated usage windows without credential metadata", () => {
    const usageLimits = { checkedAt: "2026-12-01T09:00:00Z", credentialFingerprint: "fixture", windows: [
      { id: "primary", label: "5-hour window", kind: "session", usedPercent: 25, resetsAt: "2026-12-01T10:00:00Z" },
      { id: "invalid", label: "Invalid", kind: "other", usedPercent: -1 },
    ] };
    const base = { instanceId: "codex", driver: "codex", enabled: true, installed: true,
      status: "ready", models: [], usageLimits };
    const rows = normalizeCatalog({ defaultRuntimeMode: "auto", providers: [
      { ...base, auth: { status: "authenticated" } },
      { ...base, auth: { status: "authenticated" }, usageLimits: { ...usageLimits, unavailable: { reason: "unsupported" } } },
      { ...base, auth: { status: "unauthenticated" } },
    ] });
    expect(rows.map(row => row.usageWindows)).toEqual([
      [{ id: "primary", label: "5-hour window", usedPercent: 25, resetsAt: "2026-12-01T10:00:00Z" }],
      undefined,
      undefined,
    ]);
  });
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
