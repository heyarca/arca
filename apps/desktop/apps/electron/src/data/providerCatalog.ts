import type { ChatModel, ChatOption, ChatProvider, ChatUsageWindow } from "../../../desktop/src/data/contract";

type Descriptor = { id: string; role?: string; type: string; options?: { id: string; label: string; isDefault?: boolean }[] };
type EngineModel = { slug: string; name: string; isDefault?: boolean; meetingGateway?: boolean; capabilities?: { optionDescriptors?: Descriptor[] } | null };
type EngineProvider = {
  instanceId: string; driver: string; displayName?: string; enabled: boolean; installed: boolean;
  auth: { status: ChatProvider["authStatus"]; type?: string; claudeSubscriptionRoute?: "subscription" | "customServer" | "other" }; status: string; availability?: string; unavailableReason?: string;
  usageLimits?: unknown;
  versionAdvisory?: { canUpdate?: boolean; currentVersion?: string | null; latestVersion?: string | null; status?: string };
  message?: string; modelsRetained?: boolean;
  /** Null while the engine is still finding out how the sign-in is paid for. */
  subscription?: boolean | null; meetingGateway?: boolean; meetingSubscription?: boolean | null; models: EngineModel[]; supportedRuntimeModes?: string[]; setup?: ChatProvider["setup"];
};
export type ProviderCatalog = { providers: EngineProvider[]; defaultRuntimeMode: string };
const runtimeModes = ["approval-required", "auto-accept-edits", "auto", "full-access"];

function choices(descriptor?: Descriptor): ChatOption[] {
  if (descriptor?.id === "fastMode" && descriptor.type === "boolean") {
    return [{ id: "standard", name: "Standard" }, { id: "fast", name: "Fast" }];
  }
  return descriptor?.options?.map(o => ({ id: o.id, name: o.label, isDefault: o.isDefault })) ?? [];
}
function model(m: EngineModel): ChatModel {
  const descriptors = m.capabilities?.optionDescriptors ?? [];
  return { id: m.slug, name: m.name, isDefault: m.isDefault,
    ...(typeof m.meetingGateway === "boolean" ? { meetingGateway: m.meetingGateway } : {}),
    reasoningLevels: choices(descriptors.find(d => d.role === "reasoning" || ["effort", "reasoningEffort"].includes(d.id))),
    speedTiers: choices(descriptors.find(d => ["fastMode", "serviceTier"].includes(d.id))) };
}
// Only forward display fields from T3's ServerProviderUsageLimits contract.
function usageWindows(value: unknown): ChatUsageWindow[] {
  if (!value || typeof value !== "object" || ("unavailable" in value && value.unavailable)
    || !("windows" in value) || !Array.isArray(value.windows)) return [];
  const windows: unknown[] = value.windows;
  return windows.flatMap(window => {
    if (!window || typeof window !== "object" || !("id" in window) || typeof window.id !== "string"
      || !("label" in window) || typeof window.label !== "string" || !("usedPercent" in window)
      || typeof window.usedPercent !== "number" || !Number.isFinite(window.usedPercent)
      || window.usedPercent < 0 || window.usedPercent > 100) return [];
    const resetsAt = "resetsAt" in window && typeof window.resetsAt === "string" ? window.resetsAt : undefined;
    return [{ id: window.id, label: window.label, usedPercent: window.usedPercent, resetsAt }];
  });
}
export function normalizeCatalog(catalog: ProviderCatalog): ChatProvider[] {
  return catalog.providers.map(p => {
    const accessModes = runtimeModes.filter(mode => !p.supportedRuntimeModes?.length || p.supportedRuntimeModes.includes(mode));
    const available = p.enabled && p.installed && p.availability !== "unavailable" && p.auth.status !== "unauthenticated"
      && (p.auth.status === "authenticated" || p.status === "ready" || p.modelsRetained === true);
    const state = !p.enabled || p.status === "disabled" ? "disabled"
      : p.auth.status === "unknown" && (p.status === "checking" || (!p.installed && p.status === "warning")) ? "checking"
      : !p.installed ? "install"
      : p.auth.status === "unauthenticated" ? "signIn" : p.subscription === null ? "checking" : available ? "ready" : "attention";
    const windows = p.enabled && p.installed && p.auth.status === "authenticated" ? usageWindows(p.usageLimits) : [];
    return { id: p.instanceId, ...(windows.length ? { usageWindows: windows } : {}), driver: p.driver, name: p.displayName ?? p.driver, available, state, setup: p.setup,
      customClaudeServer: p.driver === "claudeAgent" && (p.auth.claudeSubscriptionRoute === "customServer"
        || (p.auth.claudeSubscriptionRoute === undefined && p.auth.type === "customEndpoint")),
      ...(p.versionAdvisory?.status === "behind_latest" && p.versionAdvisory.canUpdate && p.installed ? { update: { current: p.versionAdvisory.currentVersion ?? undefined, latest: p.versionAdvisory.latestVersion ?? undefined } } : {}),
      ...(typeof p.meetingGateway === "boolean" ? { meetingGateway: p.meetingGateway } : {}),
      ...(typeof p.meetingSubscription === "boolean" ? { meetingSubscription: p.meetingSubscription } : {}),
      authStatus: p.auth.status, ...(typeof p.subscription === "boolean" ? { subscription: p.subscription } : {}), message: p.unavailableReason ?? p.message, models: p.models.map(model),
      accessModes, defaultMode: accessModes.includes(catalog.defaultRuntimeMode) ? catalog.defaultRuntimeMode : accessModes.at(-1) };
  });
}
