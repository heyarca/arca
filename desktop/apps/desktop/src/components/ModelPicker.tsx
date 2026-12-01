import { pollWhileVisible } from "../data/visiblePolling";
import { checkProviderModels } from "../data/checkProviderModels";
import { useEffect, useMemo, useRef, useState } from "react";
import { PROVIDER_MARKS } from "../assets/providerMarks";
import type { ProviderMark } from "../assets/providerMarks";
import type { ChatProvider, ChatSelection, ChatThread, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import "../styles/model-picker.css";

// The composer's model picker, in the style of T3 Code's: provider rail, search, model list with
// ⌘1…⌘9 while open, favourites, reasoning level, speed and access mode. Everything comes from the
// engine's `listChatProviders()` (GET /v3/chat/providers); labels are the engine's own option names,
// defaults its `isDefault`, and nothing is shown that the engine did not report.
type Option = { id: string; name: string; isDefault?: boolean };
export type PickerModel = { id: string; name: string; isDefault?: boolean; reasoning: Option[]; speeds: Option[] };
type PickerProvider = ChatProvider & { mark: ProviderMark | null; access: string[] };
type ProviderModels = Omit<PickerProvider, "models"> & { models: PickerModel[] };
export type ModelChoice = { provider: string; model: string; reasoning?: string; speed?: string; access?: string };

const ACCESS_KEYS: Record<string, StringKey> = { "approval-required": "modelAccessApproval", "full-access": "modelAccessFull", "auto": "aiAuto", "auto-accept-edits": "aiAutoEdits" };
// Engine labels come in English, or as a gateway named the model ("GPT-6.2-Sol · 구독"); the words
// Arca knows follow the UI language, anything else stays as the engine reported it.
const OPTION_KEYS: Record<string, StringKey> = {
  minimal: "modelLevelMinimal", low: "modelLevelLow", medium: "modelLevelMedium", high: "modelLevelHigh",
  xhigh: "modelLevelXhigh", max: "modelLevelMax", standard: "modelSpeedStandard", fast: "modelSpeedFast",
};
const SUBSCRIPTION_SUFFIX = /\s*·\s*(구독|subscription)\s*$/i;
export function modelLabel(name: string, t: (key: StringKey) => string) {
  return name.replace(SUBSCRIPTION_SUFFIX, ` · ${t("modelSubscription")}`);
}
/** How a turn on this provider is paid for: the user's subscription, or an API key or gateway billed
 * per use. Null when the host cannot tell. Arca connects to either on its own (Min 12/01), so it says which. */
export function billingOf(provider: Pick<ChatProvider, "subscription">, modelName?: string): "subscription" | "metered" | null {
  if (provider.subscription === true || (modelName && SUBSCRIPTION_SUFFIX.test(modelName))) return "subscription";
  return provider.subscription === false ? "metered" : null;
}
export const BILLING_KEYS = { subscription: "modelBillingSubscription", metered: "modelBillingMetered" } as const satisfies Record<string, StringKey>;
function optionLabel(option: Option, t: (key: StringKey) => string) {
  const key = OPTION_KEYS[option.id.toLowerCase()];
  return key ? t(key) : option.name;
}
const FAVOURITES_KEY = "arcaModelFavourites";
const choiceKey = (threadId: string | null) => `arcaThreadModel:${threadId ?? "new"}`;
export function markFor(driver: string): ProviderMark | null {
  const key = driver.toLowerCase();
  if (Object.hasOwn(PROVIDER_MARKS, key)) return key as ProviderMark;
  if (key.includes("claude")) return "claude";
  if (key.includes("anthropic")) return "anthropic";
  if (key.includes("openai") || key.includes("codex") || key.includes("gpt")) return "openai";
  if (key.includes("gemini") || key.includes("antigravity") || key.includes("agy")) return "googlegemini";
  if (key.includes("google")) return "google";
  if (key.includes("ollama")) return "ollama";
  if (key.includes("copilot")) return "githubcopilot";
  return null;
}

export function readProviders(rows: ChatProvider[]): ProviderModels[] {
  return rows.map(p => ({
    ...p, mark: markFor(p.driver ?? p.id), access: p.accessModes,
    available: p.available && p.authStatus !== "unauthenticated",
    models: p.models.map(m => ({ ...m, reasoning: m.reasoningLevels, speeds: m.speedTiers })),
  }));
}

const pickDefault = (list: Option[], wanted: string | undefined) =>
  list.find(({ id }) => id === wanted) ?? list.find(({ isDefault }) => isDefault) ?? list[0];

/** The choice to send with a turn: only what the engine advertised for that model. */
export function selectionFor(providers: ProviderModels[], choice: ModelChoice | null) {
  const ready = providers.filter(p => p.available && p.models.length);
  const provider = ready.find(({ id }) => id === choice?.provider) ?? ready[0];
  const model = provider?.models.find(({ id }) => id === choice?.model) ?? provider?.models.find(m => m.isDefault) ?? provider?.models[0];
  if (!provider || !model) return null;
  return { provider, model, reasoning: pickDefault(model.reasoning, choice?.reasoning), speed: pickDefault(model.speeds, choice?.speed),
    access: provider.access.includes(choice?.access ?? "") ? choice!.access : provider.defaultMode ?? provider.access.at(-1) };
}

function read<T>(key: string, fallback: T): T {
  try { const raw = localStorage.getItem(key); return raw ? JSON.parse(raw) as T : fallback; } catch { return fallback; }
}
function write(key: string, value: unknown) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* per-viewer convenience only */ }
}

export function ProviderLogo({ mark, size = 16 }: { mark: ProviderMark | null; size?: number }) {
  if (!mark) return <span className="provider-logo provider-logo--none" style={{ width: size, height: size }} aria-hidden="true" />;
  const artwork = PROVIDER_MARKS[mark];
  const { path, color } = artwork;
  return <svg className="provider-logo" width={size} height={size} viewBox={"viewBox" in artwork ? artwork.viewBox : "0 0 24 24"} aria-hidden="true" focusable="false"
    style={color ? { color } : undefined}><path d={path} fillRule={mark === "kiro" || mark === "pi" ? "evenodd" : undefined} fill="currentColor" /></svg>;
}

export function ModelPicker({ data, threadId, thread, open, onOpenChange, onSelection }: {
  data: DesktopData; threadId: string | null; thread?: ChatThread; open: boolean; onOpenChange: (open: boolean) => void;
  /** What the next turn should run on, in the contract's ChatSelection shape. */
  onSelection?: (selection: ChatSelection | undefined) => void;
}) {
  const { t } = useLanguage();
  const [providers, setProviders] = useState<ProviderModels[] | null>(null);
  const [choice, setChoice] = useState<ModelChoice | null>(() => read(choiceKey(threadId), null));
  const [favourites, setFavourites] = useState<string[]>(() => read(FAVOURITES_KEY, []));
  const [rail, setRail] = useState<string>("favourites");
  const [query, setQuery] = useState("");
  const wrapper = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => { setChoice(read(choiceKey(threadId), null)); }, [threadId]);
  // The engine can start after the first paint, so an empty or failed read is retried when the
  // picker opens and when the window regains focus.
  const [refresh, setRefresh] = useState({ background: false });

  const waiting = !providers?.length || providers.some(p => p.state === "checking");
  useEffect(() => {
    const again = () => setRefresh({ background: false });
    window.addEventListener("focus", again);
    window.addEventListener("arca:providers-changed", again);
    const stop = open || waiting ? pollWhileVisible(() => setRefresh({ background: !open }), 4000, false) : undefined;
    return () => { stop?.(); window.removeEventListener("focus", again); window.removeEventListener("arca:providers-changed", again); };
  }, [open, waiting]);
  useEffect(() => {
    let current = true;
    if (!data.listChatProviders) { setProviders([]); return; }
    void Promise.resolve().then(() => data.listChatProviders!(refresh.background && !open ? { background: true } : undefined)).then(
      (raw) => { if (current) setProviders(readProviders(raw)); },
      () => { if (current) setProviders([]); },
    );
    return () => { current = false; };
  }, [data, refresh, open]);
  useEffect(() => {
    if (open && providers) checkProviderModels(data, providers);
  }, [open, data, providers]);
  const all = useMemo(() => (providers ?? []).filter(p => p.available).flatMap((provider) => provider.models.map((model) => ({ provider, model }))), [providers]);
  const saved = thread?.provider && thread.model ? { provider: thread.provider, model: thread.model, access: thread.accessMode } : null;
  const resolved = selectionFor(providers ?? [], choice ?? saved);
  const selected = resolved ? { provider: resolved.provider, model: resolved.model } : null;
  const favouriteRows = all.filter(({ provider, model }) => favourites.includes(`${provider.id}/${model.id}`));
  const activeRail = rail === "favourites" && favouriteRows.length === 0 ? (selected?.provider.id ?? providers?.[0]?.id ?? "favourites") : rail;
  const activeProvider = providers?.find(p => p.id === activeRail);
  const needle = query.trim().toLowerCase();
  const rows = (needle ? all : activeRail === "favourites" ? favouriteRows : all.filter(({ provider }) => provider.id === activeRail))
    .filter(({ provider, model }) => !needle || `${provider.name} ${model.name}`.toLowerCase().includes(needle));
  const effective = resolved ? { reasoning: resolved.reasoning?.id, speed: resolved.speed?.id, access: resolved.access } : null;
  useEffect(() => {
    onSelection?.(resolved ? { provider: resolved.provider.id, model: resolved.model.id, reasoningLevel: resolved.reasoning?.id,
      speed: resolved.speed?.id, accessMode: resolved.access } : undefined);
  }, [onSelection, resolved?.provider.id, resolved?.model.id, resolved?.reasoning?.id, resolved?.speed?.id, resolved?.access]);
  function pick(next: Partial<ModelChoice> & { provider: string; model: string }) {
    const merged: ModelChoice = { ...(choice?.provider === next.provider && choice.model === next.model ? choice : {}), ...next };
    setChoice(merged);
    write(choiceKey(threadId), merged);
  }
  function toggleFavourite(key: string) {
    const next = favourites.includes(key) ? favourites.filter((item) => item !== key) : [...favourites, key];
    setFavourites(next);
    write(FAVOURITES_KEY, next);
  }
  useEffect(() => {
    if (!open) return;
    search.current?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); onOpenChange(false); return; }
      // ⌘1…⌘9 pick a model while the picker is open; the shell's thread jump stands down.
      if ((event.metaKey || event.ctrlKey) && /^[1-9]$/.test(event.key)) {
        const row = rows[Number(event.key) - 1];
        event.preventDefault();
        event.stopImmediatePropagation();
        if (row) { pick({ provider: row.provider.id, model: row.model.id }); onOpenChange(false); }
      }
    }
    function onPointer(event: PointerEvent) { if (!wrapper.current?.contains(event.target as Node)) onOpenChange(false); }
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer);
    return () => { window.removeEventListener("keydown", onKey, true); window.removeEventListener("pointerdown", onPointer); };
  });
  const accessLabel = (mode: string) => ACCESS_KEYS[mode] ? t(ACCESS_KEYS[mode]!) : mode;
  const summary = resolved ? resolved.model.name.replace(SUBSCRIPTION_SUFFIX, "") : t("modelPickerNone");
  const billing = resolved ? billingOf(resolved.provider, resolved.model.name) : null;
  // The model, then which AI runs it and how it is paid for (a subscription, or an API key billed per use).
  const spoken = resolved ? [resolved.model.name.replace(SUBSCRIPTION_SUFFIX, ""), resolved.reasoning && optionLabel(resolved.reasoning, t),
    `· ${resolved.provider.name}`, `· ${t(billing ? BILLING_KEYS[billing] : "modelBillingUnknown")}`].filter(Boolean).join(" ") : summary;
  return (
    <div className="model-picker" ref={wrapper}>
      <button type="button" className="model-picker-button" aria-haspopup="dialog" aria-expanded={open}
        aria-label={`${t("modelPicker")}: ${spoken}`} title={spoken} onClick={() => onOpenChange(!open)}>
        <ProviderLogo mark={selected?.provider.mark ?? null} size={14} />
        <span className="model-picker-summary">{summary}</span>
        <span className="model-picker-billing" data-billing={billing ?? "unknown"}>{t(billing === "metered" ? "modelBillingMeteredShort" : billing === "subscription" ? "modelBillingSubscription" : "modelBillingUnknownShort")}</span>
        <span className="model-picker-caret" aria-hidden="true"><Icon name="chevron" /></span>
      </button>
      {open && <div className="model-popover" role="dialog" aria-label={t("modelPicker")}>
        {providers !== null && providers.length === 0 ? <div className="model-empty"><h3>{t("modelPickerEmpty")}</h3><p>{t("modelPickerEmptyDetail")}</p></div> : <>
          <div className="model-popover-main">
            <nav className="model-rail" aria-label={t("modelProviders")}>
              <button type="button" className="model-rail-item" aria-current={activeRail === "favourites" || undefined}
                aria-label={t("modelFavourites")} title={t("modelFavourites")} onClick={() => setRail("favourites")}><span className="model-star" data-on=""><Icon name="star" /></span></button>
              {(providers ?? []).map((provider) => <button key={provider.id} type="button" className="model-rail-item"
                aria-current={activeRail === provider.id || undefined} aria-label={provider.name} title={provider.message ?? provider.name} data-unavailable={!provider.available || undefined}
                onClick={() => { setRail(provider.id); setQuery(""); }}><ProviderLogo mark={provider.mark} size={18} /></button>)}
            </nav>
            <div className="model-list-column">
              <label className="model-search"><Icon name="search" />
                <input ref={search} type="search" value={query} onChange={(event) => setQuery(event.target.value)}
                  placeholder={t("modelSearch")} aria-label={t("modelSearch")} /></label>
              {activeProvider && !activeProvider.available && !needle ? <div className="model-note"><strong>{activeProvider.name}</strong><p>{activeProvider.message || t("aiSignInNeeded")}</p><button type="button" onClick={() => { onOpenChange(false); window.dispatchEvent(new Event("arca:provider-settings")); }}>{t("aiConnect")}</button></div> : rows.length === 0 ? <p className="model-note">{t(activeRail === "favourites" ? "modelNoFavourites" : "modelNoMatches")}</p>
                : <ul className="model-list" role="listbox" aria-label={t("modelPicker")}>{rows.map(({ provider, model }, index) => {
                  const key = `${provider.id}/${model.id}`;
                  const isSelected = selected?.provider.id === provider.id && selected.model.id === model.id;
                  return <li key={key} className="model-row" role="option" aria-selected={isSelected}>
                    <button type="button" className="model-row-pick" onClick={() => { pick({ provider: provider.id, model: model.id }); onOpenChange(false); }}>
                      <ProviderLogo mark={provider.mark} size={16} />
                      <span className="model-row-name">{modelLabel(model.name, t)}</span>
                      {index < 9 && <kbd>{t("threadShortcut").replace("{n}", String(index + 1))}</kbd>}
                    </button>
                    <button type="button" className="model-row-star" aria-pressed={favourites.includes(key)}
                      aria-label={`${t("modelFavourite")}: ${modelLabel(model.name, t)}`} onClick={() => toggleFavourite(key)}>
                      <span className="model-star" data-on={favourites.includes(key) || undefined}><Icon name="star" /></span></button>
                  </li>;
                })}</ul>}
            </div>
            {selected && selected.model.reasoning.length > 0 && <div className="model-reasoning" role="radiogroup" aria-label={t("modelReasoning")}>
              <h3>{t("modelReasoning")}</h3>
              {selected.model.reasoning.map((level) => <button key={level.id} type="button" role="radio" aria-checked={effective?.reasoning === level.id}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, reasoning: level.id })}>{optionLabel(level, t)}</button>)}
            </div>}
          </div>
          {selected && (selected.model.speeds.length > 0 || selected.provider.access.length > 0) && <div className="model-footer">
            {selected.model.speeds.length > 0 && <div className="model-segment" role="radiogroup" aria-label={t("modelSpeed")}>
              {selected.model.speeds.map((speed) => <button key={speed.id} type="button" role="radio" aria-checked={effective?.speed === speed.id}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, speed: speed.id })}>{speed.id === "default" ? t("modelSpeedStandard") : speed.id === "priority" ? t("modelSpeedFast") : optionLabel(speed, t)}</button>)}
            </div>}
            {selected.provider.access.length > 0 && <div className="model-segment" role="radiogroup" aria-label={t("modelAccess")}>
              {selected.provider.access.map((access) => <button key={access} type="button" role="radio" aria-checked={effective?.access === access}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, access })}>{accessLabel(access)}</button>)}
            </div>}
          </div>}
        </>}
      </div>}
    </div>
  );
}
