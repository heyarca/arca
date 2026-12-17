import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ComposerCommands, ComposerFile, ComposerScope, DesktopData, SkillEntry } from "../data/contract";
import { BUILTIN_ORDER, isNavigationCommand, rank, SKILL_PREFIX, skillQuery, type BuiltinCommand, type ComposerTrigger } from "../data/composerMenu";
import type { StringKey, Translate } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon, type IconName } from "./Icon";

export type ComposerMenuSource = {
  data: Pick<DesktopData, "composerFiles" | "composerCommands" | "skillCatalog">;
  scope: ComposerScope;
  /** Arca's own commands this chat can run now. */
  builtins?: Partial<Record<BuiltinCommand, () => void>>;
};

export type ComposerMenuItem =
  | { kind: "file"; key: string; path: string; directory: boolean }
  | { kind: "builtin"; key: string; id: BuiltinCommand }
  | { kind: "command"; key: string; name: string; description?: string | null; hint?: string | null }
  | { kind: "skill"; key: string; name: string; label: string; description?: string | null }
  | { kind: "arca"; key: string; label: string; description: string; prompt: string };

const BUILTIN_TEXT: Record<BuiltinCommand, [StringKey, StringKey]> = {
  new: ["cmdNew", "cmdNewDetail"], clear: ["cmdClear", "cmdClearDetail"], model: ["cmdModel", "cmdModelDetail"],
  "usage-limits": ["cmdUsageLimits", "cmdUsageLimitsDetail"], "clear-queue": ["cmdClearQueue", "cmdClearQueueDetail"],
  terminal: ["cmdTerminal", "cmdTerminalDetail"], diff: ["cmdDiff", "cmdDiffDetail"], commit: ["cmdCommit", "cmdCommitDetail"],
  "agent-skills": ["cmdAgentSkills", "cmdAgentSkillsDetail"],
  "agent-sessions": ["cmdAgentSessions", "cmdAgentSessionsDetail"],
  calendar: ["cmdCalendar", "cmdCalendarDetail"],
};
const BUILTIN_ICON: Record<BuiltinCommand, IconName> = {
  new: "plus", clear: "sync", model: "sparkles", "usage-limits": "insights", "clear-queue": "close", terminal: "terminal", diff: "edit", commit: "check",
  "agent-skills": "link", "agent-sessions": "search", calendar: "calendar",
};
/** The footer's keycaps and what they do. */
const KEYS: [StringKey, StringKey][] = [["composerMenuKeyMove", "composerMenuMove"], ["composerMenuKeySelect", "composerMenuSelect"], ["composerMenuKeyClose", "composerMenuClose"]];
const MAX_COMMANDS = 60;
/** The folder a scope searches: its thread, else its project. Results and picked files carry it. */
export const workspaceOf = (scope: ComposerScope) => JSON.stringify([scope.threadId ?? null, scope.threadId ? null : scope.projectId ?? null]);
type Catalog = { commands: ComposerCommands | "error"; arca: SkillEntry[] };

/** What the open menu lists. Files come from the engine's workspace search; commands load once per folder and provider. */
export function useComposerMenu(source: ComposerMenuSource | undefined, trigger: (ComposerTrigger & { atStart: boolean }) | null, canNavigate: boolean) {
  const { lang, t } = useLanguage();
  const [found, setFiles] = useState<{ workspace: string; query: string; entries: ComposerFile[]; truncated: boolean } | { workspace: string; error: true } | null>(null);
  const workspace = source ? workspaceOf(source.scope) : "";
  // Matches from another folder are never offered here.
  const files = found?.workspace !== workspace ? null : "error" in found ? "error" as const : found;
  const [catalog, setCatalog] = useState<{ key: string; value: Catalog } | null>(null);
  const scopeKey = source ? JSON.stringify([source.scope.threadId ?? null, source.scope.projectId ?? null, source.scope.provider ?? null]) : "";
  const hasFolder = Boolean(source?.scope.threadId || source?.scope.projectId);
  const pathQuery = trigger?.kind === "path" && source?.data.composerFiles && hasFolder ? trigger.query : null;
  useEffect(() => {
    if (pathQuery === null || !source?.data.composerFiles) return;
    const abort = new AbortController();
    const asked = workspace;
    // Typing settles before asking; the previous matches stay up meanwhile.
    const timer = setTimeout(() => {
      source.data.composerFiles!(source.scope, pathQuery, abort.signal).then(
        (result) => { if (!abort.signal.aborted) setFiles({ workspace: asked, query: pathQuery, ...result }); },
        () => { if (!abort.signal.aborted) setFiles({ workspace: asked, error: true }); });
    }, 70);
    return () => { clearTimeout(timer); abort.abort(); };
    // The scope object is new each render; scopeKey says when it changed.
  }, [pathQuery, scopeKey]);
  const slash = trigger?.kind === "slash" || trigger?.kind === "skill";
  useEffect(() => {
    if (!slash || !source || (catalog?.key === scopeKey && catalog.value.commands !== "error")) return;
    const abort = new AbortController();
    const key = scopeKey;
    setCatalog(null);
    Promise.all([
      source.data.composerCommands ? source.data.composerCommands(source.scope, abort.signal).catch(() => "error" as const) : { commands: [], skills: [] },
      source.data.skillCatalog ? source.data.skillCatalog().catch(() => []) : [],
    ]).then(([commands, arca]) => { if (!abort.signal.aborted) setCatalog({ key, value: { commands, arca } }); });
    return () => abort.abort();
    // The scope object is new each render; scopeKey says when it changed.
  }, [slash, scopeKey]);

  if (!trigger || !source) return { items: [] as ComposerMenuItem[], status: null as StringKey | null, truncated: false };
  if (trigger.kind === "path") {
    if (!source.data.composerFiles) return { items: [], status: null, truncated: false };
    if (!hasFolder) return { items: [], status: "composerMenuNoFolder" as StringKey, truncated: false };
    if (files === "error") return { items: [], status: "composerMenuError" as StringKey, truncated: false };
    const items: ComposerMenuItem[] = (files?.entries ?? []).map((e) => ({ kind: "file", key: "file:" + e.path, path: e.path, directory: e.kind === "directory" }));
    const settled = files?.query === trigger.query;
    return { items, truncated: Boolean(files?.truncated), status: items.length ? null : (settled ? "composerMenuNoFiles" : "composerMenuSearching") as StringKey };
  }
  if (trigger.kind === "skill") {
    const loaded = catalog?.key === scopeKey ? catalog.value : null;
    const skills = loaded && loaded.commands !== "error" ? loaded.commands.skills : [];
    const items = rank(skills, trigger.query, (s) => [s.name, s.label]).map((s): ComposerMenuItem => ({ kind: "skill", key: "skill:" + s.name, ...s }));
    const status: StringKey | null = loaded?.commands === "error" ? "composerMenuError" : items.length ? null : loaded === null ? "composerMenuLoading" : "composerMenuNoSkills";
    return { items, status, truncated: false };
  }
  const builtins = BUILTIN_ORDER.filter((id) => source.builtins?.[id]);
  const loaded = catalog?.key === scopeKey ? catalog.value : null;
  const commands = loaded && loaded.commands !== "error" ? loaded.commands : { commands: [], skills: [] };
  const arca = loaded ? loaded.arca : [];
  const q = trigger.query;
  const skill = skillQuery(q);
  const skills = rank(commands.skills, skill.query, (s) => [s.name, s.label]).map((s): ComposerMenuItem => ({ kind: "skill", key: "skill:" + s.name, ...s }));
  const all: ComposerMenuItem[] = skill.only ? skills : [
    ...rank(builtins.filter((id) => canNavigate || !isNavigationCommand(id)), q, (id) => [id, t(BUILTIN_TEXT[id][0])])
      .map((id): ComposerMenuItem => ({ kind: "builtin", key: "builtin:" + id, id })),
    // A provider runs its commands only from the start of the message (T3 slashCommandItemsForPromptPosition); a send is trimmed.
    ...(trigger.atStart ? rank(commands.commands.filter((c) => !builtins.includes(c.name as BuiltinCommand)), q, (c) => [c.name])
      .map((c): ComposerMenuItem => ({ kind: "command", key: "command:" + c.name, ...c })) : []),
    ...skills,
    ...rank(arca.flatMap((s) => {
      const prompt = lang === "ko" ? s.tryPromptKo : s.tryPromptEn;
      return prompt ? [{ id: s.id, label: lang === "ko" ? s.nameKo : s.nameEn, description: lang === "ko" ? s.blurbKo : s.blurbEn, prompt }] : [];
    }), q, (s) => [s.id, s.label]).map((s): ComposerMenuItem => ({ kind: "arca", key: "arca:" + s.id, label: s.label, description: s.description, prompt: s.prompt })),
  ];
  // Skills asked for by name are all listed; the mixed list stops at MAX_COMMANDS and says so.
  const items = skill.only ? all : all.slice(0, MAX_COMMANDS);
  const status: StringKey | null = loaded?.commands === "error" ? "composerMenuError"
    : items.length ? null : loaded === null ? "composerMenuLoading" : "composerMenuNoCommands";
  return { items, status, truncated: all.length > items.length };
}

const GROUP: Record<ComposerMenuItem["kind"], StringKey> = {
  file: "composerMenuFiles", builtin: "composerMenuArcaCommands", command: "composerMenuCommands", skill: "composerMenuSkills", arca: "composerMenuArcaSkills",
};

/** The text under the list for a row. A file has none; its row already shows its folder. */
function describe(item: ComposerMenuItem, t: Translate) {
  const text = item.kind === "builtin" ? t(BUILTIN_TEXT[item.id][1]) : item.kind === "file" ? null : item.description;
  return text?.trim() || null;
}

/** The suggestion list above the field (T3 ComposerCommandMenu). The field keeps focus; the list follows it.
 * Under the list, the active row's whole description (Prime TUI autocomplete). */
export function ComposerMenuList({ id, items, active, status, truncated, onHover, onPick }: {
  id: string; items: ComposerMenuItem[]; active: number; status: StringKey | null; truncated: boolean;
  onHover: (index: number) => void; onPick: (item: ComposerMenuItem) => void;
}) {
  const { t } = useLanguage();
  const list = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    list.current?.querySelector<HTMLElement>("[aria-selected=\"true\"]")?.scrollIntoView?.({ block: "nearest" });
  }, [active, items]);
  const descriptions = items.map((item) => describe(item, t));
  return <div className="composer-menu" data-testid="composer-menu">
    {items.length > 0 && <ul ref={list} id={id} role="listbox" aria-label={t(GROUP[items[0]!.kind])}>
      {items.map((item, i) => {
        const heading = i === 0 || items[i - 1]!.kind !== item.kind;
        return <li key={item.key} role="presentation">
          {heading && <span className="composer-menu-group" aria-hidden="true">{t(GROUP[item.kind])}</span>}
          <div role="option" id={`${id}-${i}`} aria-selected={i === active} aria-describedby={i === active && descriptions[i] ? `${id}-${i}-description` : undefined}
            className="composer-menu-item" onMouseDown={(event) => event.preventDefault()} onClick={() => onPick(item)}
            // Only a moving pointer takes the highlight: a row that opens or slides under a resting one does not (T3 ComposerCommandMenu).
            onMouseMove={() => { if (i !== active) onHover(i); }}>
            <Row item={item} />
          </div>
        </li>;
      })}
    </ul>}
    {/* Every row's description, so the area keeps one height and the list stays put while the active row changes; only
        the active one shows. Keyed by the active row, so its text starts at the top. */}
    {descriptions.some(Boolean) && <div key={items[active]?.key} className="composer-menu-description">
      {descriptions.map((text, i) => text && <p key={items[i]!.key} id={`${id}-${i}-description`} data-active={i === active || undefined}>{text}</p>)}
    </div>}
    {status && <p className="composer-menu-status" role="status">{t(status)}</p>}
    {truncated && <p className="composer-menu-status">{t("composerMenuMore")}</p>}
    <p className="composer-menu-keys" aria-hidden="true">
      {KEYS.map(([key, label]) => <span key={key}><kbd>{t(key)}</kbd>{t(label)}</span>)}
    </p>
  </div>;
}

function Row({ item }: { item: ComposerMenuItem }) {
  const { t } = useLanguage();
  switch (item.kind) {
    case "file": {
      const cut = item.path.lastIndexOf("/");
      return <><Icon name={item.directory ? "library" : "note"} /><span className="composer-menu-name">{item.path.slice(cut + 1)}</span>
        {cut > 0 && <span className="composer-menu-detail">{item.path.slice(0, cut)}</span>}</>;
    }
    case "builtin":
      return <><Icon name={BUILTIN_ICON[item.id]} /><span className="composer-menu-name">{"/" + item.id}</span>
        <span className="composer-menu-detail">{t(BUILTIN_TEXT[item.id][0])}</span></>;
    case "command":
      return <><Icon name="terminal" /><span className="composer-menu-name">{"/" + item.name}</span>
        {item.hint && <span className="composer-menu-detail">{item.hint}</span>}</>;
    case "skill":
      return <><Icon name="sparkles" /><span className="composer-menu-name"><span className="composer-menu-prefix">{SKILL_PREFIX}</span>{item.name}</span>
        {item.label !== item.name && <span className="composer-menu-detail">{item.label}</span>}</>;
    case "arca":
      return <><Icon name="bolt" /><span className="composer-menu-name">{item.label}</span></>;
  }
}
