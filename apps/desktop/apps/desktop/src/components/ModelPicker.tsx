import { pollWhileVisible } from "../data/visiblePolling";
import { checkProviderModels } from "../data/checkProviderModels";
import { baseName, canSelectAutomatically, currentModels, routeOf } from "../data/modelFilter";
import { useEffect, useMemo, useRef, useState } from "react";
import { PROVIDER_MARKS } from "../assets/providerMarks";
import type { ProviderMark } from "../assets/providerMarks";
import type { ChatProvider, ChatSelection, ChatThread, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import { SearchField } from "./SearchField";
import "../styles/model-picker.css";
import "../styles/chat-runs.css";

// The composer's model picker, in the style of T3 Code's: provider rail, search, model list with
// ⌘1…⌘9 while open, favourites, reasoning level, speed and access mode. Everything comes from the
// engine's `listChatProviders()` (GET /v3/chat/providers); labels are the engine's own option names,
// defaults its `isDefault`, and nothing is shown that the engine did not report.
type Option = { id: string; name: string; isDefault?: boolean };
export type PickerModel = { id: string; name: string; isDefault?: boolean; reasoning: Option[]; speeds: Option[] };
type PickerProvider = ChatProvider & { mark: ProviderMark | null; access: string[] };
type ProviderModels = Omit<PickerProvider, "models"> & { models: PickerModel[] };
export type ModelChoice = { provider: string; model: string; reasoning?: string; speed?: string; access?: string; allowMetered?: boolean;
  /** Who allowed the usage-billed route. The permission counts for that owner only. */
  allowedBy?: string };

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
export function billingOf(provider: Pick<ChatProvider, "subscription" | "customClaudeServer">, modelName?: string): keyof typeof BILLING_KEYS | null {
  const route = provider.subscription === false ? "metered" : routeOf(modelName ?? "", provider.subscription);
  if (route === "subscription") return route;
  if (provider.customClaudeServer) return "gateway";
  return route === "metered" ? "api" : null;

}
// Full access is the default and the picker no longer offers the modes; Settings → AI providers keeps them
// as an advanced preference, read here so a chosen mode still rides along with each turn.
export const ACCESS_PREFERENCE_KEY = "arcaAccessMode";
export const ACCESS_CHANGED = "arca:access-changed";
export const ACCESS_MODE_KEYS = ACCESS_KEYS;
export function readAccessPreference(): string | undefined {
  try { return localStorage.getItem(ACCESS_PREFERENCE_KEY) ?? undefined; } catch { return undefined; }
}
export const BILLING_KEYS = { subscription: "modelBillingSubscription", api: "modelBillingMetered", gateway: "modelBillingGateway" } as const satisfies Record<string, StringKey>;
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
export function selectionFor(providers: ProviderModels[], choice: ModelChoice | null, accessPreference?: string) {
  const ready = providers.filter(p => p.available && p.models.length);
  const chosen = ready.find(p => p.id === choice?.provider);
  const exact = chosen?.models.find(m => m.id === choice?.model);
  const allowMetered = Boolean(chosen && exact && choice?.allowMetered && !canSelectAutomatically(exact.name, chosen.subscription));
  const automatic = ready.map(p => ({ ...p, models: p.models.filter(m => canSelectAutomatically(m.name, p.subscription)) }))
    .filter(p => p.models.length);
  const provider = allowMetered ? chosen : automatic.find(p => p.id === chosen?.id)
    ?? automatic.find(p => p.subscription === true) ?? automatic[0];
  const model = provider?.models.find(m => provider.id === choice?.provider && m.id === choice.model)
    ?? provider?.models.find(m => m.isDefault) ?? provider?.models[0];
  if (!provider || !model) return null;
  const options = provider.id === choice?.provider && model.id === choice.model ? choice : null;
  // Full access unless Settings says otherwise; otherwise the engine's default, else the most permissive mode.
  const access = provider.access.includes(accessPreference ?? "") ? accessPreference
    : provider.defaultMode ?? (provider.access.includes("full-access") ? "full-access" : provider.access.at(-1));
  return { provider, model, reasoning: pickDefault(model.reasoning, options?.reasoning), speed: pickDefault(model.speeds, options?.speed), access, allowMetered };
}

function read<T>(key: string, fallback: T): T {
  try { const raw = localStorage.getItem(key); return raw ? JSON.parse(raw) as T : fallback; } catch { return fallback; }
}
function write(key: string, value: unknown) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* per-viewer convenience only */ }
}
/** The saved choice. Another owner on this Mac keeps the model as a preference but has to allow a usage-billed route again. */
function readChoice(owner: string, threadId: string | null): ModelChoice | null {
  const saved = read<ModelChoice | null>(choiceKey(threadId), null);
  return saved?.allowMetered && saved.allowedBy !== owner ? { ...saved, allowMetered: false } : saved;
}

export function rememberMeteredChoice(threadId: string, selection: ChatSelection | undefined, owner: string) {
  if (!selection?.allowMetered || !selection.provider || !selection.model) return;
  write(choiceKey(threadId), {
    provider: selection.provider, model: selection.model,
    reasoning: selection.reasoningLevel, speed: selection.speed, allowMetered: true, allowedBy: owner,
  } satisfies ModelChoice);
}

export function ProviderLogo({ mark, size = 16 }: { mark: ProviderMark | null; size?: number }) {
  if (!mark) return <span className="provider-logo provider-logo--none" style={{ width: size, height: size }} aria-hidden="true" />;
  const artwork = PROVIDER_MARKS[mark];
  const { path, color } = artwork;
  return <svg className="provider-logo" width={size} height={size} viewBox={"viewBox" in artwork ? artwork.viewBox : "0 0 24 24"} aria-hidden="true" focusable="false"
    style={color ? { color } : undefined}><path d={path} fillRule={mark === "kiro" || mark === "pi" ? "evenodd" : undefined} fill="currentColor" /></svg>;
}

/** Reasoning as a small segmented control: Low / Medium / High, the current level if it lies beyond them, and "More" for the rest. */
function ReasoningControl({ levels, current, onPick, t }: { levels: Option[]; current: string | undefined; onPick: (id: string) => void; t: (key: StringKey) => string }) {
  const [more, setMore] = useState(false);
  const named = levels.filter(({ id }) => ["low", "medium", "high"].includes(id.toLowerCase()));
  const core = named.length ? named : levels.slice(0, 3);
  const extra = levels.filter(level => !core.includes(level));
  const shown = more ? levels : levels.filter(level => core.includes(level) || level.id === current);
  return <div className="model-reasoning">
    <span className="model-reasoning-label" aria-hidden="true">{t("modelReasoning")}</span>
    <div className="model-segment" role="radiogroup" aria-label={t("modelReasoning")}>
      {shown.map((level) => <button key={level.id} type="button" role="radio" aria-checked={current === level.id} onClick={() => onPick(level.id)}>{optionLabel(level, t)}</button>)}
    </div>
    {extra.length > 0 && <button type="button" className="model-reasoning-more" aria-expanded={more} onClick={() => setMore(!more)}>{t(more ? "modelReasoningLess" : "modelReasoningMore")}</button>}
  </div>;
}

export function ModelPicker({ data, threadId, thread, open, onOpenChange, onSelection, onPicked, owner = "local" }: {
  data: DesktopData; threadId: string | null; thread?: ChatThread; open: boolean; onOpenChange: (open: boolean) => void;
  /** What the next turn should run on, in the contract's ChatSelection shape. */
  onSelection?: (selection: ChatSelection | undefined) => void;
  /** The model the person picked here themselves, while it can run: at once, and again when the chat opens. */
  onPicked?: (pick: { provider: string; model: string; allowMetered: boolean }) => void;
  /** Whose chat this is: a usage-billed route is allowed per owner. */
  owner?: string;
}) {
  const { t } = useLanguage();
  const [providers, setProviders] = useState<ProviderModels[] | null>(null);
  // A choice belongs to one chat of one owner: in the frame a switch takes, it is not the next chat's.
  const scope = JSON.stringify([owner, threadId]);
  const [held, setHeld] = useState(() => ({ scope, choice: readChoice(owner, threadId) }));
  const choice = held.scope === scope ? held.choice : readChoice(owner, threadId);
  const [favourites, setFavourites] = useState<string[]>(() => read(FAVOURITES_KEY, []));
  const [rail, setRail] = useState<string>("favourites");
  const [query, setQuery] = useState("");
  const wrapper = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => { setHeld({ scope, choice: readChoice(owner, threadId) }); }, [scope, owner, threadId]);
  // A new chat started in a project picks up that project's default model.
  useEffect(() => {
    if (threadId) return;
    const again = () => setHeld({ scope, choice: readChoice(owner, null) });
    window.addEventListener("arca:new-chat-model", again);
    return () => window.removeEventListener("arca:new-chat-model", again);
  }, [scope, owner, threadId]);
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
  const usable = useMemo(() => (providers ?? []).filter(p => p.available), [providers]);
  const all = useMemo(() => usable.flatMap((provider) => provider.models.map((model) => ({ provider, model }))), [usable]);
  const [showAll, setShowAll] = useState(false);
  const [accessPreference, setAccessPreference] = useState(readAccessPreference);
  useEffect(() => {
    const again = () => setAccessPreference(readAccessPreference());
    window.addEventListener(ACCESS_CHANGED, again);
    return () => window.removeEventListener(ACCESS_CHANGED, again);
  }, []);
  const saved = thread?.provider && thread.model ? { provider: thread.provider, model: thread.model } : null;
  const resolved = selectionFor(providers ?? [], choice ?? saved, accessPreference);
  const selected = resolved ? { provider: resolved.provider, model: resolved.model } : null;
  const favouriteRows = all.filter(({ provider, model }) => favourites.includes(`${provider.id}/${model.id}`));
  const activeRail = rail === "favourites" && favouriteRows.length === 0 || (rail !== "favourites" && !usable.some(p => p.id === rail))
    ? (selected?.provider.id ?? usable[0]?.id ?? "favourites") : rail;
  const activeProvider = usable.find(p => p.id === activeRail);
  const needle = query.trim().toLowerCase();
  // Calm by default: one row per model, current generation. Search and "Show all models" reach the rest.
  const current = activeProvider ? currentModels(activeProvider.models, activeProvider.subscription, selected?.provider.id === activeProvider.id ? selected.model.id : undefined) : [];
  const shown = showAll ? activeProvider?.models ?? [] : current;
  const hidden = (activeProvider?.models.length ?? 0) - current.length;
  const rows = (needle ? all : activeRail === "favourites" ? favouriteRows : shown.map((model) => ({ provider: activeProvider!, model })))
    .filter(({ provider, model }) => !needle || `${provider.name} ${model.name}`.toLowerCase().includes(needle));
  const effective = resolved ? { reasoning: resolved.reasoning?.id, speed: resolved.speed?.id } : null;
  useEffect(() => {
    onSelection?.(resolved ? { provider: resolved.provider.id, model: resolved.model.id, reasoningLevel: resolved.reasoning?.id,
      speed: resolved.speed?.id, accessMode: resolved.access, ...(resolved.allowMetered ? { allowMetered: true } : {}) } : undefined);
  }, [onSelection, resolved?.provider.id, resolved?.model.id, resolved?.reasoning?.id, resolved?.speed?.id, resolved?.access, resolved?.allowMetered]);
  const own = resolved && resolved.provider.id === choice?.provider && resolved.model.id === choice.model ? resolved : null;
  useEffect(() => {
    if (own) onPicked?.({ provider: own.provider.id, model: own.model.id, allowMetered: own.allowMetered });
  }, [onPicked, scope, own?.provider.id, own?.model.id, own?.allowMetered]);
  // ⌘⇧M opens the picker and ⌘⇧E steps the effort to the next level (T3). An IME or the terminal keeps its keys.
  const levels = resolved?.model.reasoning ?? [];
  const cycle = () => {
    if (!resolved || levels.length < 2) return;
    const at = levels.findIndex(level => level.id === resolved.reasoning?.id);
    pick({ provider: resolved.provider.id, model: resolved.model.id, reasoning: levels[(at + 1) % levels.length]!.id });
    setEffortNote(optionLabel(levels[(at + 1) % levels.length]!, t));
  };
  const [effortNote, setEffortNote] = useState<string | null>(null);
  useEffect(() => { if (!effortNote) return; const timer = setTimeout(() => setEffortNote(null), 1800); return () => clearTimeout(timer); }, [effortNote]);
  const shortcut = useRef({ cycle, toggle: () => onOpenChange(!open) });
  shortcut.current = { cycle, toggle: () => onOpenChange(!open) };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || !event.shiftKey || event.altKey || event.repeat || event.isComposing) return;
      if ((event.target as Element | null)?.closest?.(".terminal-panel")) return;
      const key = event.key.toLowerCase();
      if (key === "m") { event.preventDefault(); shortcut.current.toggle(); }
      else if (key === "e") { event.preventDefault(); shortcut.current.cycle(); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  // Another provider takes over a thread that another one started: its history is handed over, not shared.
  const handoff = Boolean(saved && resolved && saved.provider !== resolved.provider.id);

  function openProviderSettings() { onOpenChange(false); window.dispatchEvent(new Event("arca:provider-settings")); }
  function pick(next: Partial<ModelChoice> & { provider: string; model: string }) {
    const provider = usable.find(p => p.id === next.provider);
    const model = provider?.models.find(m => m.id === next.model);
    const allowMetered = provider && model && !canSelectAutomatically(model.name, provider.subscription);
    const merged: ModelChoice = { ...(choice?.provider === next.provider && choice.model === next.model ? choice : {}), ...next,
      allowMetered, allowedBy: allowMetered ? owner : undefined };
    setHeld({ scope, choice: merged });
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
      if (event.metaKey && /^[1-9]$/.test(event.key)) {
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
  // The list is read from the engine, which may still have to start.
  const summary = resolved ? baseName(resolved.model.name) : t(providers === null ? "loading" : "modelPickerNone");
  const billing = resolved ? billingOf(resolved.provider, resolved.model.name) : null;
  // The model, then which AI runs it and how it is paid for. The button itself says so only when it is not a subscription.
  const spoken = resolved ? [summary, resolved.reasoning && optionLabel(resolved.reasoning, t),
    `· ${resolved.provider.name}`, `· ${t(billing ? BILLING_KEYS[billing] : "modelBillingUnknown")}`].filter(Boolean).join(" ") : summary;
  const usageTooltip = t("modelBillingUsageTooltip");
  const usageRoute = billing === "api" || billing === "gateway";
  return (
    <div className="model-picker" ref={wrapper}>
      <button type="button" className="model-picker-button" aria-haspopup="dialog" aria-expanded={open}
        aria-label={`${t("modelPicker")}: ${spoken}`} title={usageRoute ? `${spoken}. ${usageTooltip}` : spoken} onClick={() => onOpenChange(!open)}>
        <ProviderLogo mark={selected?.provider.mark ?? null} size={14} />
        <span className="model-picker-summary">{summary}</span>
        {resolved && billing !== "subscription" && (billing || resolved.provider.state !== "checking") && <span className="model-picker-billing">{t(billing === "api" ? "modelBillingMeteredShort" : billing ? BILLING_KEYS[billing] : "modelBillingUnknownShort")}</span>}
        <span className="model-picker-caret" aria-hidden="true"><Icon name="chevron" /></span>
      </button>
      {effortNote && <span className="usage-chip" role="status">{t("modelEffortNow").replace("{level}", effortNote)}</span>}
      {handoff && !effortNote && <span className="usage-chip" role="status" title={t("handoffDetail")}>{t("handoffNotice").replace("{name}", resolved!.provider.name)}</span>}
      {open && <div className="model-popover" role="dialog" aria-label={t("modelPicker")}>
        {providers !== null && usable.length === 0 ? <div className="model-empty"><h3>{t("modelPickerEmpty")}</h3><p>{t("modelPickerEmptyDetail")}</p>
          {providers.length > 0 && <button type="button" onClick={openProviderSettings}>{t("modelOtherAis")}</button>}</div> : <>
          <div className="model-popover-main">
            <nav className="model-rail" aria-label={t("modelProviders")}>
              <button type="button" className="model-rail-item" aria-current={activeRail === "favourites" || undefined}
                aria-label={t("modelFavourites")} title={t("modelFavourites")} onClick={() => setRail("favourites")}><span className="model-star" data-on=""><Icon name="star" /></span></button>
              {usable.map((provider) => <button key={provider.id} type="button" className="model-rail-item"
                aria-current={activeRail === provider.id || undefined} aria-label={provider.name} title={provider.name}
                onClick={() => { setRail(provider.id); setQuery(""); }}><ProviderLogo mark={provider.mark} size={18} /></button>)}
              {(providers ?? []).length > usable.length && <button type="button" className="model-rail-item model-rail-other"
                aria-label={t("modelOtherAis")} title={t("modelOtherAis")} onClick={openProviderSettings}><Icon name="plus" /></button>}
            </nav>
            <div className="model-list-column">
              <SearchField compact ref={search} value={query} onChange={(event) => setQuery(event.target.value)}
                placeholder={t("modelSearch")} aria-label={t("modelSearch")} />
              {rows.length === 0 ? <p className="model-note">{t(activeRail === "favourites" && !needle ? "modelNoFavourites" : "modelNoMatches")}</p>
                : <ul className="model-list" role="listbox" aria-label={t("modelPicker")}>{rows.map(({ provider, model }, index) => {
                  const key = `${provider.id}/${model.id}`;
                  const isSelected = selected?.provider.id === provider.id && selected.model.id === model.id;
                  const route = billingOf(provider, model.name);
                  return <li key={key} className="model-row" role="option" aria-selected={isSelected}>
                    <button type="button" className="model-row-pick" onClick={() => { pick({ provider: provider.id, model: model.id }); onOpenChange(false); }}>
                      <ProviderLogo mark={provider.mark} size={16} />
                      <span className="model-row-name">{baseName(model.name)}</span>
                      {(route === "api" || route === "gateway") && <span className="model-row-tag" title={usageTooltip}>{t(route === "api" ? "modelBillingMeteredShort" : BILLING_KEYS.gateway)}</span>}

                      {index < 9 && <kbd>{t("threadShortcut").replace("{n}", String(index + 1))}</kbd>}
                    </button>
                    <button type="button" className="model-row-star" aria-pressed={favourites.includes(key)}
                      aria-label={`${t("modelFavourite")}: ${modelLabel(model.name, t)}`} onClick={() => toggleFavourite(key)}>
                      <span className="model-star" data-on={favourites.includes(key) || undefined}><Icon name="star" /></span></button>
                  </li>;
                })}</ul>}
              {!needle && activeRail !== "favourites" && (hidden > 0 || showAll) && <button type="button" className="model-show-all" aria-pressed={showAll}
                onClick={() => setShowAll(!showAll)}>{t(showAll ? "modelShowLess" : "modelShowAll")}</button>}
            </div>
          </div>
          {selected && (selected.model.reasoning.length > 0 || selected.model.speeds.length > 1) && <div className="model-footer">
            {selected.model.reasoning.length > 0 && <ReasoningControl levels={selected.model.reasoning} current={effective?.reasoning} t={t}
              onPick={(reasoning) => pick({ provider: selected.provider.id, model: selected.model.id, reasoning })} />}
            {selected.model.speeds.length > 1 && <div className="model-segment" role="radiogroup" aria-label={t("modelSpeed")}>
              {selected.model.speeds.map((speed) => <button key={speed.id} type="button" role="radio" aria-checked={effective?.speed === speed.id}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, speed: speed.id })}>{speed.id === "default" ? t("modelSpeedStandard") : speed.id === "priority" ? t("modelSpeedFast") : optionLabel(speed, t)}</button>)}
            </div>}
          </div>}
        </>}
      </div>}
    </div>
  );
}
