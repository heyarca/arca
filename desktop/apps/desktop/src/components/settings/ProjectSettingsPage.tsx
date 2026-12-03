import { useEffect, useState } from "react";
import type { ChatProject, ChatProvider, DesktopData } from "../../data/contract";
import type { ProjectIcon, ProjectScript, ProjectSettings, ProjectSettingsPatch } from "../../data/admin";
import { reasonOf } from "../../data/useLoad";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const PREVIEW_HINT = "http://localhost:3000";

const COLORS = ["gray", "red", "orange", "amber", "yellow", "green", "teal", "sky", "blue", "violet", "pink"] as const;
const AGES = [null, 7, 14, 30, 90] as const;
type IconKind = "none" | "emoji" | "monogram";
const iconKind = (icon: ProjectIcon | null): IconKind => (icon?.kind === "emoji" || icon?.kind === "monogram" ? icon.kind : "none");
const blankScript = (n: number): ProjectScript => ({ id: `action-${n}`, name: "", command: "", icon: "play", runOnWorktreeCreate: false });
const DEFAULT_RULES = { worktreeKeepWhen: "uncommitted-changes", worktreeAfterDays: null, worktreeSettledAfterDays: null, worktreeOnMerge: false, worktreeOnDelete: false, worktreeUnchanged: false } as const;

/** One project's own settings: default model and folder mode, an icon, actions and worktree cleanup. */
export function ProjectSettingsPage({ data }: { data: DesktopData }) {
  const { t } = useLanguage();
  const [projects, setProjects] = useState<ChatProject[]>();
  const [id, setId] = useState("");
  useEffect(() => {
    let current = true;
    void data.listProjects?.().then(list => { if (current) { setProjects(list); setId(previous => previous || list[0]?.id || ""); } }, () => { if (current) setProjects([]); });
    return () => { current = false; };
  }, [data]);
  if (!data.admin || !projects) return <section className="sa-section"><p className="sa-note" role="status">{t("loading")}</p></section>;
  if (!projects.length) return <section className="sa-section"><p className="sa-note">{t("saNoProjects")}</p></section>;
  return <>
    <section className="sa-section">
      <label className="sa-field">{t("saProject")}
        <select value={id} onChange={event => setId(event.currentTarget.value)}>{projects.map(p => <option key={p.id} value={p.id}>{p.title}</option>)}</select></label>
    </section>
    {id && <ProjectForm key={id} data={data} id={id} canWorktree={projects.find(p => p.id === id)?.canWorktree === true} />}
  </>;
}

function ProjectForm({ data, id, canWorktree }: { data: DesktopData; id: string; canWorktree: boolean }) {
  const { t } = useLanguage();
  const admin = data.admin!;
  const [saved, setSaved] = useState<ProjectSettings>();
  const [draft, setDraft] = useState<ProjectSettings>();
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [state, setState] = useState<"idle" | "saving" | "saved" | "failed">("idle");
  const [reason, setReason] = useState<string>();
  const [loadFailed, setLoadFailed] = useState(false);
  useEffect(() => {
    let current = true;
    void admin.projectSettings(id).then(value => { if (current) { setSaved(value); setDraft(value); } }, () => { if (current) setLoadFailed(true); });
    void data.listChatProviders?.().then(list => { if (current) setProviders(list); }, () => undefined);
    return () => { current = false; };
  }, [admin, data, id]);
  if (loadFailed) return <section className="sa-section"><p className="sa-error" role="alert">{t("loadError")}</p></section>;
  if (!draft || !saved) return <section className="sa-section"><p className="sa-note" role="status">{t("loading")}</p></section>;
  const set = (patch: Partial<ProjectSettings>) => { setState("idle"); setDraft({ ...draft, ...patch }); };
  const same = JSON.stringify(draft) === JSON.stringify(saved);
  const scripts = draft.scripts;
  const setScript = (index: number, next: ProjectScript) => set({ scripts: scripts.map((s, i) => i === index ? next : s) });
  const model = draft.defaultModelSelection ? `${draft.defaultModelSelection.instanceId}\n${draft.defaultModelSelection.model}` : "";
  const cleanup = draft.worktreeCleanup;
  const rules = cleanup.rules ?? DEFAULT_RULES;
  const mono = draft.projectIcon?.kind === "monogram" ? draft.projectIcon : null;
  async function save() {
    const d = draft!, s = saved!;
    const changed = (a: unknown, b: unknown) => JSON.stringify(a) !== JSON.stringify(b);
    const patch: ProjectSettingsPatch = {};
    if (changed(d.defaultModelSelection, s.defaultModelSelection)) patch.defaultModelSelection = d.defaultModelSelection;
    if (d.defaultThreadEnvMode !== s.defaultThreadEnvMode) patch.defaultThreadEnvMode = d.defaultThreadEnvMode;
    if (d.autoPull !== s.autoPull) patch.autoPull = d.autoPull;
    if (changed(d.projectIcon, s.projectIcon)) patch.projectIcon = d.projectIcon;
    if (changed(d.scripts, s.scripts)) patch.scripts = d.scripts;
    if (changed(d.worktreeCleanup, s.worktreeCleanup)) patch.worktreeCleanup = { mode: d.worktreeCleanup.mode, ...(d.worktreeCleanup.rules ? { rules: d.worktreeCleanup.rules } : {}) };
    setState("saving"); setReason(undefined);
    try { const next = await admin.updateProjectSettings(id, patch); setSaved(next); setDraft(next); setState("saved"); }
    catch (error) { setState("failed"); setReason(reasonOf(error)); }
  }
  return <>
    <section className="sa-section" aria-label={t("saProjectDefaults")}>
      <h3>{t("saProjectDefaults")}</h3>
      <label className="sa-field">{t("saDefaultModel")}
        <select value={model} onChange={event => {
          const [instanceId, name] = event.currentTarget.value.split("\n");
          set({ defaultModelSelection: instanceId && name ? { instanceId, model: name } : null });
        }}>
          <option value="">{t("saAppDefault")}</option>
          {providers.filter(p => p.available).flatMap(p => p.models.map(m => <option key={`${p.id}\n${m.id}`} value={`${p.id}\n${m.id}`}>{`${p.name} · ${m.name}`}</option>))}
        </select></label>
      {canWorktree && <label className="sa-field">{t("saStartIn")}
        <select value={draft.defaultThreadEnvMode ?? ""} onChange={event => set({ defaultThreadEnvMode: (event.currentTarget.value || null) as ProjectSettings["defaultThreadEnvMode"] })}>
          <option value="">{t("saAppDefault")}</option><option value="local">{t("saStartFolder")}</option><option value="worktree">{t("saStartWorktree")}</option></select></label>}
      {canWorktree && <label className="sa-row"><span>{t("saAutoPull")}<small>{t("saAutoPullNote")}</small></span>
        <input type="checkbox" role="switch" aria-label={t("saAutoPull")} checked={draft.autoPull} onChange={event => set({ autoPull: event.currentTarget.checked })} /></label>}
      <div className="sa-field">{t("saIcon")}
        <div className="sa-actions">
          <select aria-label={t("saIcon")} value={iconKind(draft.projectIcon)} onChange={event => {
            const next = event.currentTarget.value as IconKind;
            set({ projectIcon: next === "emoji" ? { kind: "emoji", emoji: "📁" } : next === "monogram" ? { kind: "monogram", text: draft.title.slice(0, 2).toUpperCase() || "A", color: "orange" } : null });
          }}><option value="none">{t("saIconNone")}</option><option value="emoji">{t("saIconEmoji")}</option><option value="monogram">{t("saIconLetters")}</option></select>
          {draft.projectIcon?.kind === "emoji" && <input className="sa-input" aria-label={t("saIconEmoji")} value={draft.projectIcon.emoji} maxLength={8} onChange={event => set({ projectIcon: { kind: "emoji", emoji: event.currentTarget.value.trim() } })} />}
          {mono && <>
            <input className="sa-input" aria-label={t("saIconLetters")} value={mono.text} maxLength={4} onChange={event => set({ projectIcon: { ...mono, text: event.currentTarget.value.trim() } })} />
            <select aria-label={t("saIconColor")} value={mono.color} onChange={event => set({ projectIcon: { ...mono, color: event.currentTarget.value } })}>{COLORS.map(c => <option key={c} value={c}>{c}</option>)}</select></>}
        </div></div>
    </section>
    <section className="sa-section" aria-label={t("saActions")}>
      <h3>{t("saActions")}</h3>
      <p className="sa-note">{t("saActionsNote")}</p>
      {scripts.map((script, index) => <div key={script.id} className="sa-script">
        <label className="sa-field">{t("saActionName")}<input value={script.name} maxLength={64} onChange={event => setScript(index, { ...script, name: event.currentTarget.value })} /></label>
        <label className="sa-field">{t("saActionCommand")}<textarea rows={2} value={script.command} onChange={event => setScript(index, { ...script, command: event.currentTarget.value })} /></label>
        <label className="sa-field">{t("saActionPreview")}<input value={script.previewUrl ?? ""} placeholder={PREVIEW_HINT} onChange={event => {
          const rest = { ...script };
          delete rest.previewUrl;
          setScript(index, event.currentTarget.value ? { ...rest, previewUrl: event.currentTarget.value } : rest);
        }} /></label>
        <label className="sa-row"><span>{t("saActionOnWorktree")}</span><input type="checkbox" role="switch" aria-label={t("saActionOnWorktree")} checked={script.runOnWorktreeCreate} onChange={event => setScript(index, { ...script, runOnWorktreeCreate: event.currentTarget.checked })} /></label>
        <div className="sa-actions"><button type="button" className="button danger" onClick={() => set({ scripts: scripts.filter((_, i) => i !== index) })}>{t("saRemove")}</button></div>
      </div>)}
      <div className="sa-actions"><button type="button" className="button" disabled={scripts.length >= 32} onClick={() => {
        let n = scripts.length + 1;
        while (scripts.some(s => s.id === `action-${n}`)) n += 1;
        set({ scripts: [...scripts, blankScript(n)] });
      }}>{t("saAddAction")}</button></div>
    </section>
    {canWorktree && <section className="sa-section" aria-label={t("saProjectCleanup")}>
      <h3>{t("saProjectCleanup")}</h3>
      <label className="sa-field">{t("saCleanupMode")}
        <select value={cleanup.mode} onChange={event => { const mode = event.currentTarget.value as typeof cleanup.mode; set({ worktreeCleanup: { mode, rules: mode === "custom" ? { ...rules } : null } }); }}>
          <option value="inherit">{t("saCleanupInherit")}</option><option value="off">{t("saCleanupOff")}</option><option value="custom">{t("saCleanupCustom")}</option></select></label>
      {cleanup.mode === "custom" && <>
        <label className="sa-field">{t("saWorktreeAge")}
          <select value={String(rules.worktreeAfterDays ?? "")} onChange={event => set({ worktreeCleanup: { mode: "custom", rules: { ...rules, worktreeAfterDays: event.currentTarget.value ? Number(event.currentTarget.value) : null } } })}>
            {AGES.map(days => <option key={String(days)} value={days ?? ""}>{days === null ? t("saNever") : t("saAfterDays").replace("{days}", String(days))}</option>)}</select></label>
        <label className="sa-row"><span>{t("saOnDelete")}</span><input type="checkbox" role="switch" aria-label={t("saOnDelete")} checked={rules.worktreeOnDelete} onChange={event => set({ worktreeCleanup: { mode: "custom", rules: { ...rules, worktreeOnDelete: event.currentTarget.checked } } })} /></label>
        <label className="sa-row"><span>{t("saOnMerge")}</span><input type="checkbox" role="switch" aria-label={t("saOnMerge")} checked={rules.worktreeOnMerge} onChange={event => set({ worktreeCleanup: { mode: "custom", rules: { ...rules, worktreeOnMerge: event.currentTarget.checked } } })} /></label></>}
    </section>}
    <div className="sa-actions">
      <button type="button" className="button primary" disabled={same || state === "saving" || scripts.some(s => !s.name.trim() || !s.command.trim())} onClick={() => void save()}>{t(state === "saving" ? "saSaving" : "saSave")}</button>
      {state === "saved" && <span className="sa-note" role="status">{t("saSaved")}</span>}
      {state === "failed" && <span className="sa-error" role="alert">{reason ?? t("saSaveFailed")}</span>}
    </div>
  </>;
}
