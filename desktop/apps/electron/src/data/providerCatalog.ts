import type { ChatModel, ChatOption, ChatProvider } from "../../../desktop/src/data/contract";

type Descriptor = { id: string; role?: string; type: string; options?: { id: string; label: string; isDefault?: boolean }[] };
type EngineModel = { slug: string; name: string; isDefault?: boolean; capabilities?: { optionDescriptors?: Descriptor[] } | null };
type EngineProvider = {
  instanceId: string; driver: string; displayName?: string; enabled: boolean; installed: boolean;
  auth: { status: ChatProvider["authStatus"]; type?: string; claudeSubscriptionRoute?: "subscription" | "customServer" | "other" }; status: string; availability?: string; unavailableReason?: string;
  message?: string; modelsRetained?: boolean; subscription?: boolean; models: EngineModel[]; supportedRuntimeModes?: string[]; setup?: ChatProvider["setup"];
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
    reasoningLevels: choices(descriptors.find(d => d.role === "reasoning" || ["effort", "reasoningEffort"].includes(d.id))),
    speedTiers: choices(descriptors.find(d => ["fastMode", "serviceTier"].includes(d.id))) };
}
export function normalizeCatalog(catalog: ProviderCatalog): ChatProvider[] {
  return catalog.providers.map(p => {
    const accessModes = runtimeModes.filter(mode => !p.supportedRuntimeModes?.length || p.supportedRuntimeModes.includes(mode));
    const available = p.enabled && p.installed && p.availability !== "unavailable" && p.auth.status !== "unauthenticated"
      && (p.auth.status === "authenticated" || p.status === "ready" || p.modelsRetained === true);
    const state = !p.enabled || p.status === "disabled" ? "disabled"
      : p.auth.status === "unknown" && (p.status === "checking" || (!p.installed && p.status === "warning")) ? "checking"
      : !p.installed ? "install"
      : p.auth.status === "unauthenticated" ? "signIn" : available ? "ready" : "attention";
    return { id: p.instanceId, driver: p.driver, name: p.displayName ?? p.driver, available, state, setup: p.setup,
      customClaudeServer: p.driver === "claudeAgent" && (p.auth.claudeSubscriptionRoute === "customServer"
        || (p.auth.claudeSubscriptionRoute === undefined && p.auth.type === "customEndpoint")),
      authStatus: p.auth.status, ...(typeof p.subscription === "boolean" ? { subscription: p.subscription } : {}), message: p.unavailableReason ?? p.message, models: p.models.map(model),
      accessModes, defaultMode: accessModes.includes(catalog.defaultRuntimeMode) ? catalog.defaultRuntimeMode : accessModes.at(-1) };
  });
}
