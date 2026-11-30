import { useEffect, useMemo, useRef, useState } from "react";
import { PROVIDER_MARKS } from "../assets/providerMarks";
import type { ProviderMark } from "../assets/providerMarks";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import "../styles/model-picker.css";

// The composer's model picker, in the style of T3 Code's: provider rail, search, model list with
// ⌘1…⌘9 while open, favourites, reasoning level, speed and access mode. The list comes from the
// engine worker's chat contract member `listChatProviders()` (optional on DesktopData until it
// lands); every field is read defensively and nothing is shown that the engine did not report.
export type PickerModel = { id: string; name: string; reasoning: string[]; speeds: string[]; access: string[] };
export type PickerProvider = { id: string; name: string; mark: ProviderMark | null; models: PickerModel[] };
export type ModelChoice = { provider: string; model: string; reasoning?: string; speed?: string; access?: string };

const REASONING_KEYS: Record<string, StringKey> = {
  low: "modelReasoningLow", medium: "modelReasoningMedium", high: "modelReasoningHigh",
  xhigh: "modelReasoningXHigh", "extra-high": "modelReasoningXHigh", extrahigh: "modelReasoningXHigh", max: "modelReasoningMax",
};
const SPEED_KEYS: Record<string, StringKey> = { standard: "modelSpeedStandard", fast: "modelSpeedFast" };
const ACCESS_KEYS: Record<string, StringKey> = { full: "modelAccessFull", "full-access": "modelAccessFull", ask: "modelAccessAsk", "read-only": "modelAccessReadOnly", readonly: "modelAccessReadOnly" };
const FAVOURITES_KEY = "arcaModelFavourites";
const choiceKey = (threadId: string | null) => `arcaThreadModel:${threadId ?? "new"}`;

const strings = (value: unknown): string[] => Array.isArray(value) ? value.filter((item): item is string => typeof item === "string" && item.trim() !== "") : [];
const str = (value: unknown) => typeof value === "string" && value.trim() ? value.trim() : null;

function markFor(id: string, name: string): ProviderMark | null {
  const key = `${id} ${name}`.toLowerCase();
  if (key.includes("claude")) return "claude";
  if (key.includes("anthropic")) return "anthropic";
  if (key.includes("openai") || key.includes("codex") || key.includes("gpt")) return "openai";
  if (key.includes("gemini") || key.includes("antigravity") || key.includes("agy")) return "googlegemini";
  if (key.includes("google")) return "google";
  if (key.includes("ollama")) return "ollama";
  if (key.includes("copilot")) return "githubcopilot";
  return null;
}

/** Normalises whatever the engine returns; malformed rows are dropped, never guessed. */
export function readProviders(raw: unknown): PickerProvider[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry): PickerProvider[] => {
    if (!entry || typeof entry !== "object") return [];
    const row = entry as Record<string, unknown>;
    const id = str(row.id);
    if (!id) return [];
    const name = str(row.name) ?? str(row.label) ?? id;
    const models = (Array.isArray(row.models) ? row.models : []).flatMap((model): PickerModel[] => {
      if (!model || typeof model !== "object") return [];
      const m = model as Record<string, unknown>;
      const modelId = str(m.id);
      if (!modelId) return [];
      return [{ id: modelId, name: str(m.name) ?? str(m.label) ?? modelId,
        reasoning: strings(m.reasoningLevels ?? m.reasoning), speeds: strings(m.speeds), access: strings(m.accessModes ?? m.access) }];
    });
    if (models.length === 0 || row.signedIn === false) return [];
    return [{ id, name, mark: markFor(id, name), models }];
  });
}

function read<T>(key: string, fallback: T): T {
  try { const raw = localStorage.getItem(key); return raw ? JSON.parse(raw) as T : fallback; } catch { return fallback; }
}
function write(key: string, value: unknown) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* per-viewer convenience only */ }
}

export function ProviderLogo({ mark, size = 16 }: { mark: ProviderMark | null; size?: number }) {
  if (!mark) return <span className="provider-logo provider-logo--none" style={{ width: size, height: size }} aria-hidden="true" />;
  const { path, color } = PROVIDER_MARKS[mark];
  return <svg className="provider-logo" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" focusable="false"
    style={color ? { color } : undefined}><path d={path} fill="currentColor" /></svg>;
}

export function ModelPicker({ data, threadId, open, onOpenChange }: {
  data: DesktopData; threadId: string | null; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const { t } = useLanguage();
  const [providers, setProviders] = useState<PickerProvider[] | null>(null);
  const [choice, setChoice] = useState<ModelChoice | null>(() => read(choiceKey(threadId), null));
  const [favourites, setFavourites] = useState<string[]>(() => read(FAVOURITES_KEY, []));
  const [rail, setRail] = useState<string>("favourites");
  const [query, setQuery] = useState("");
  const wrapper = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => { setChoice(read(choiceKey(threadId), null)); }, [threadId]);
  useEffect(() => {
    let current = true;
    const list = (data as DesktopData & { listChatProviders?: () => Promise<unknown> }).listChatProviders;
    if (!list) { setProviders([]); return; }
    void Promise.resolve().then(() => list.call(data)).then(
      (raw) => { if (current) setProviders(readProviders(raw)); },
      () => { if (current) setProviders([]); },
    );
    return () => { current = false; };
  }, [data]);
  const all = useMemo(() => (providers ?? []).flatMap((provider) => provider.models.map((model) => ({ provider, model }))), [providers]);
  const selected = all.find(({ provider, model }) => provider.id === choice?.provider && model.id === choice.model) ?? all[0] ?? null;
  const favouriteRows = all.filter(({ provider, model }) => favourites.includes(`${provider.id}/${model.id}`));
  const activeRail = rail === "favourites" && favouriteRows.length === 0 ? (providers?.[0]?.id ?? "favourites") : rail;
  const needle = query.trim().toLowerCase();
  const rows = (needle ? all : activeRail === "favourites" ? favouriteRows : all.filter(({ provider }) => provider.id === activeRail))
    .filter(({ provider, model }) => !needle || `${provider.name} ${model.name}`.toLowerCase().includes(needle));
  const effective = selected ? {
    reasoning: choice?.reasoning && selected.model.reasoning.includes(choice.reasoning) ? choice.reasoning : selected.model.reasoning.includes("medium") ? "medium" : selected.model.reasoning[0],
    speed: choice?.speed && selected.model.speeds.includes(choice.speed) ? choice.speed : selected.model.speeds[0],
    access: choice?.access && selected.model.access.includes(choice.access) ? choice.access : selected.model.access[0],
  } : null;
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
  const label = (keys: Record<string, StringKey>, value: string | undefined) => value ? (keys[value.toLowerCase()] ? t(keys[value.toLowerCase()]!) : value) : null;
  const summary = selected ? [selected.model.name, label(REASONING_KEYS, effective?.reasoning)].filter(Boolean).join(" ") : t("modelPickerNone");
  return (
    <div className="model-picker" ref={wrapper}>
      <button type="button" className="model-picker-button" aria-haspopup="dialog" aria-expanded={open}
        aria-label={`${t("modelPicker")}: ${summary}`} title={t("modelPicker")} onClick={() => onOpenChange(!open)}>
        <ProviderLogo mark={selected?.provider.mark ?? null} size={14} />
        <span className="model-picker-summary">{summary}</span>
        <span className="model-picker-caret" aria-hidden="true"><Icon name="chevron" /></span>
      </button>
      {open && <div className="model-popover" role="dialog" aria-label={t("modelPicker")}>
        {providers !== null && providers.length === 0 ? <div className="model-empty"><h3>{t("modelPickerEmpty")}</h3><p>{t("modelPickerEmptyDetail")}</p></div> : <>
          <div className="model-popover-main">
            <nav className="model-rail" aria-label={t("modelProviders")}>
              <button type="button" className="model-rail-item" aria-current={activeRail === "favourites" || undefined}
                aria-label={t("modelFavourites")} title={t("modelFavourites")} onClick={() => setRail("favourites")}><span className="model-star" data-on=""><Icon name="star" /></span></button>
              {(providers ?? []).map((provider) => <button key={provider.id} type="button" className="model-rail-item"
                aria-current={activeRail === provider.id || undefined} aria-label={provider.name} title={provider.name}
                onClick={() => { setRail(provider.id); setQuery(""); }}><ProviderLogo mark={provider.mark} size={18} /></button>)}
            </nav>
            <div className="model-list-column">
              <label className="model-search"><Icon name="search" />
                <input ref={search} type="search" value={query} onChange={(event) => setQuery(event.target.value)}
                  placeholder={t("modelSearch")} aria-label={t("modelSearch")} /></label>
              {rows.length === 0 ? <p className="model-note">{t(activeRail === "favourites" ? "modelNoFavourites" : "modelNoMatches")}</p>
                : <ul className="model-list" role="listbox" aria-label={t("modelPicker")}>{rows.map(({ provider, model }, index) => {
                  const key = `${provider.id}/${model.id}`;
                  const isSelected = selected?.provider.id === provider.id && selected.model.id === model.id;
                  return <li key={key} className="model-row" role="option" aria-selected={isSelected}>
                    <button type="button" className="model-row-pick" onClick={() => { pick({ provider: provider.id, model: model.id }); onOpenChange(false); }}>
                      <ProviderLogo mark={provider.mark} size={16} />
                      <span className="model-row-name">{model.name}</span>
                      {index < 9 && <kbd>{t("threadShortcut").replace("{n}", String(index + 1))}</kbd>}
                    </button>
                    <button type="button" className="model-row-star" aria-pressed={favourites.includes(key)}
                      aria-label={`${t("modelFavourite")}: ${model.name}`} onClick={() => toggleFavourite(key)}>
                      <span className="model-star" data-on={favourites.includes(key) || undefined}><Icon name="star" /></span></button>
                  </li>;
                })}</ul>}
            </div>
            {selected && selected.model.reasoning.length > 0 && <div className="model-reasoning" role="radiogroup" aria-label={t("modelReasoning")}>
              <h3>{t("modelReasoning")}</h3>
              {selected.model.reasoning.map((level) => <button key={level} type="button" role="radio" aria-checked={effective?.reasoning === level}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, reasoning: level })}>{label(REASONING_KEYS, level)}</button>)}
            </div>}
          </div>
          {selected && (selected.model.speeds.length > 0 || selected.model.access.length > 0) && <div className="model-footer">
            {selected.model.speeds.length > 0 && <div className="model-segment" role="radiogroup" aria-label={t("modelSpeed")}>
              {selected.model.speeds.map((speed) => <button key={speed} type="button" role="radio" aria-checked={effective?.speed === speed}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, speed })}>{label(SPEED_KEYS, speed)}</button>)}
            </div>}
            {selected.model.access.length > 0 && <div className="model-segment" role="radiogroup" aria-label={t("modelAccess")}>
              {selected.model.access.map((access) => <button key={access} type="button" role="radio" aria-checked={effective?.access === access}
                onClick={() => pick({ provider: selected.provider.id, model: selected.model.id, access })}>{label(ACCESS_KEYS, access)}</button>)}
            </div>}
          </div>}
        </>}
      </div>}
    </div>
  );
}
