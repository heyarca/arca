import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ComposerCommands, ComposerFile, ComposerScope, DesktopData, SkillEntry } from "../data/contract";
import { BUILTIN_ORDER, rank, type BuiltinCommand, type ComposerTrigger } from "../data/composerMenu";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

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
};
const MAX_COMMANDS = 60;
/** The folder a scope searches: its thread, else its project. Results and picked files carry it. */
export const workspaceOf = (scope: ComposerScope) => JSON.stringify([scope.threadId ?? null, scope.threadId ? null : scope.projectId ?? null]);
type Catalog = { commands: ComposerCommands; arca: SkillEntry[] };

/** What the open menu lists. Files come from the engine's workspace search; commands load once per folder and provider. */
export function useComposerMenu(source: ComposerMenuSource | undefined, trigger: ComposerTrigger | null) {
  const { lang, t } = useLanguage();
  const [found, setFiles] = useState<{ workspace: string; query: string; entries: ComposerFile[]; truncated: boolean } | { workspace: string; error: true } | null>(null);
  const workspace = source ? workspaceOf(source.scope) : "";
  // Matches from another folder are never offered here.
  const files = found?.workspace !== workspace ? null : "error" in found ? "error" as const : found;
  const [catalog, setCatalog] = useState<{ key: string; value: Catalog | "error" } | null>(null);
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
    if (!slash || !source || catalog?.key === scopeKey) return;
    const abort = new AbortController();
    const key = scopeKey;
    Promise.all([
      source.data.composerCommands ? source.data.composerCommands(source.scope, abort.signal) : { commands: [], skills: [] },
      source.data.skillCatalog ? source.data.skillCatalog().catch(() => []) : [],
    ]).then(([commands, arca]) => { if (!abort.signal.aborted) setCatalog({ key, value: { commands, arca } }); },
      () => { if (!abort.signal.aborted) setCatalog({ key, value: "error" }); });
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
    const skills = loaded && loaded !== "error" ? loaded.commands.skills : [];
    const items = rank(skills, trigger.query, (s) => [s.name, s.label]).map((s): ComposerMenuItem => ({ kind: "skill", key: "skill:" + s.name, ...s })).slice(0, MAX_COMMANDS);
    return { items, status: items.length ? null : (loaded === null ? "composerMenuLoading" : "composerMenuNoSkills") as StringKey, truncated: false };
  }
  const builtins = BUILTIN_ORDER.filter((id) => source.builtins?.[id]);
  const loaded = catalog?.key === scopeKey ? catalog.value : null;
  const commands = loaded && loaded !== "error" ? loaded.commands : { commands: [], skills: [] };
  const arca = loaded && loaded !== "error" ? loaded.arca : [];
  const q = trigger.query;
  const items: ComposerMenuItem[] = [
    ...rank(builtins, q, (id) => [id, t(BUILTIN_TEXT[id][0])]).map((id): ComposerMenuItem => ({ kind: "builtin", key: "builtin:" + id, id })),
    ...rank(commands.commands.filter((c) => !builtins.includes(c.name as BuiltinCommand)), q, (c) => [c.name])
      .map((c): ComposerMenuItem => ({ kind: "command", key: "command:" + c.name, ...c })),
    ...rank(commands.skills, q, (s) => [s.name, s.label]).map((s): ComposerMenuItem => ({ kind: "skill", key: "skill:" + s.name, ...s })),
    ...rank(arca.flatMap((s) => {
      const prompt = lang === "ko" ? s.tryPromptKo : s.tryPromptEn;
      return prompt ? [{ id: s.id, label: lang === "ko" ? s.nameKo : s.nameEn, description: lang === "ko" ? s.blurbKo : s.blurbEn, prompt }] : [];
    }), q, (s) => [s.id, s.label]).map((s): ComposerMenuItem => ({ kind: "arca", key: "arca:" + s.id, label: s.label, description: s.description, prompt: s.prompt })),
  ].slice(0, MAX_COMMANDS);
  const status: StringKey | null = items.length ? null : loaded === null ? "composerMenuLoading" : "composerMenuNoCommands";
  return { items, status, truncated: false };
}

const GROUP: Record<ComposerMenuItem["kind"], StringKey> = {
  file: "composerMenuFiles", builtin: "composerMenuArcaCommands", command: "composerMenuCommands", skill: "composerMenuSkills", arca: "composerMenuArcaSkills",
};

/** The suggestion list above the field (T3 ComposerCommandMenu). The field keeps focus; the list follows it. */
export function ComposerMenuList({ id, items, active, status, truncated, onHover, onPick }: {
  id: string; items: ComposerMenuItem[]; active: number; status: StringKey | null; truncated: boolean;
  onHover: (index: number) => void; onPick: (item: ComposerMenuItem) => void;
}) {
  const { t } = useLanguage();
  const list = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    list.current?.querySelector<HTMLElement>("[aria-selected=\"true\"]")?.scrollIntoView?.({ block: "nearest" });
  }, [active, items]);
  return <div className="composer-menu" data-testid="composer-menu">
    {items.length > 0 && <ul ref={list} id={id} role="listbox" aria-label={t(GROUP[items[0]!.kind])}>
      {items.map((item, i) => {
        const heading = i === 0 || items[i - 1]!.kind !== item.kind;
        return <li key={item.key} role="presentation">
          {heading && <span className="composer-menu-group" aria-hidden="true">{t(GROUP[item.kind])}</span>}
          <div role="option" id={`${id}-${i}`} aria-selected={i === active} className="composer-menu-item"
            onMouseDown={(event) => event.preventDefault()} onMouseEnter={() => onHover(i)} onClick={() => onPick(item)}>
            <Row item={item} />
          </div>
        </li>;
      })}
    </ul>}
    {status && <p className="composer-menu-status" role="status">{t(status)}</p>}
    {truncated && <p className="composer-menu-status">{t("composerMenuMore")}</p>}
    <p className="composer-menu-hint" aria-hidden="true">{t("composerMenuHint")}</p>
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
      return <><code>{"/" + item.id}</code><span className="composer-menu-name">{t(BUILTIN_TEXT[item.id][0])}</span>
        <span className="composer-menu-detail">{t(BUILTIN_TEXT[item.id][1])}</span></>;
    case "command":
      return <><code>{"/" + item.name}</code>{item.hint && <span className="composer-menu-hintarg">{item.hint}</span>}
        {item.description && <span className="composer-menu-detail">{item.description}</span>}</>;
    case "skill":
      return <><code>{"$" + item.name}</code>{item.label !== item.name && <span className="composer-menu-name">{item.label}</span>}
        {item.description && <span className="composer-menu-detail">{item.description}</span>}</>;
    case "arca":
      return <><Icon name="bolt" /><span className="composer-menu-name">{item.label}</span><span className="composer-menu-detail">{item.description}</span></>;
  }
}
