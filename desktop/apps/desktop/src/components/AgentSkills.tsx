import { useEffect, useId, useState } from "react";
import type { AgentSkillLinks, ChatProject, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Select, SelectItem } from "./Select";
import "../styles/settings-admin.css";
import "../styles/agent-skills.css";

type Props = {
  api: DesktopData["agentSkillLinks"];
  projects: ChatProject[];
  initialProjectId?: string;
};

type Preview = { projectId: string; result: AgentSkillLinks | "error" };

/** Settings → Agent Skills: loads the projects, then shows one project's skills. */
export function AgentSkillsPage({ data, initialProjectId }: { data: DesktopData; initialProjectId?: string }) {
  const { t } = useLanguage();
  const [projects, setProjects] = useState<ChatProject[] | "error">();
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current = true;
    void Promise.resolve().then(() => data.listProjects?.() ?? []).then(
      (list) => { if (current) setProjects(list); },
      () => { if (current) setProjects("error"); },
    );
    return () => { current = false; };
  }, [data, attempt]);
  if (projects === "error") return <section className="sa-section"><p className="sa-note" role="alert">{t("agentSkillsProjectsFailed")}</p>
    <button className="button" type="button" onClick={() => { setProjects(undefined); setAttempt(value => value + 1); }}>{t("tryAgain")}</button></section>;
  if (!projects) return <section className="sa-section"><p className="sa-note" role="status">{t("loading")}</p></section>;
  return <AgentSkills api={data.agentSkillLinks} projects={projects} initialProjectId={initialProjectId} />;
}

/** A project's Codex skills beside their Claude Code paths. Nothing is linked until Link is pressed on one skill. */
export function AgentSkills({ api, projects, initialProjectId }: Props) {
  const { t } = useLanguage();
  const pickerId = useId();
  const [selected, setSelected] = useState(initialProjectId ?? "");
  const project = projects.find(({ id }) => id === selected);
  const projectId = project?.id ?? "";
  const titleCounts = new Map<string, number>();
  for (const { title } of projects) titleCounts.set(title, (titleCounts.get(title) ?? 0) + 1);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [linking, setLinking] = useState<string | null>(null);
  const [linkError, setLinkError] = useState<string | null>(null);
  const [linkedName, setLinkedName] = useState<string | null>(null);
  const result = preview?.projectId === projectId ? preview.result : null;

  useEffect(() => {
    if (!api || !projectId) return;
    let current = true;
    void Promise.resolve().then(() => api.preview(projectId)).then(
      (result) => { if (current) setPreview({ projectId, result }); },
      () => { if (current) setPreview({ projectId, result: "error" }); },
    );
    return () => { current = false; };
  }, [api, projectId, attempt]);

  async function link(name: string, button: HTMLButtonElement) {
    if (!api || !projectId || linking !== null) return;
    setLinking(name);
    setLinkError(null);
    setLinkedName(null);
    try {
      const result = await api.link(projectId, name);
      const status = result.skills.find((skill) => skill.name === name)?.status;
      if (status && status !== "ready" && document.activeElement === button) {
        button.closest(".agent-skill-head")?.querySelector("h3")?.focus({ preventScroll: true });
      }
      if (status === "linked") setLinkedName(name);
      setPreview((previous) => {
        if (!result.partial || previous?.projectId !== projectId || previous.result === "error") {
          return { projectId, result };
        }
        const rows = new Map(previous.result.skills.map((skill) => [skill.name, skill]));
        for (const skill of result.skills) rows.set(skill.name, skill);
        return { projectId, result: { ...result, truncated: result.truncated || previous.result.truncated, skills: [...rows.values()] } };
      });
    } catch {
      setLinkError(name);
    } finally {
      setLinking(null);
    }
  }

  return (
    <section className="sa-section agent-skills" aria-label={t("agentSkills")}>
      <div className="visually-hidden" aria-live="polite" aria-atomic="true">
        {linkedName && t("agentSkillsLinkedName").replace("{name}", () => linkedName)}
      </div>
      {api && <p className="sa-note">{t("agentSkillsDetail")}</p>}
      {api && projects.length > 0 && <>
        <Select className="sa-field" label={t("agentSkillsProject")} selectedKey={projectId} isDisabled={linking !== null}
          aria-describedby={project ? `${pickerId}-path` : undefined} onSelectionChange={(key) => {
            setSelected(String(key));
            setPreview(null);
            setLinkError(null);
            setLinkedName(null);
          }}>
          <SelectItem id="">{t("agentSkillsChooseProject")}</SelectItem>
          {projects.map(({ id, title, workspaceRoot }) => {
            const name = (titleCounts.get(title) ?? 0) > 1 ? `${title} (${workspaceRoot})` : title;
            return <SelectItem key={id} id={id} textValue={name}>{name}</SelectItem>;
          })}
        </Select>
        {project && <code className="agent-skills-root" id={`${pickerId}-path`}><bdi>{project.workspaceRoot}</bdi></code>}
      </>}
      {!api ? <p className="sa-note">{t("agentSkillsUnavailable")}</p>
        : projects.length === 0 ? <p className="sa-note">{t("agentSkillsNoProjects")}</p>
          : projectId && (result === null ? <p className="sa-note" role="status">{t("agentSkillsLoading")}</p>
            : result === "error" ? <div className="agent-skills-retry">
              <p className="sa-note" role="alert">{t("agentSkillsPreviewFailed")}</p>
              <button className="button" type="button" onClick={() => {
                setPreview(null);
                setAttempt((value) => value + 1);
              }}>{t("tryAgain")}</button>
            </div> : <>
              {result.partial && <p className="sa-note" role="status">{t("agentSkillsPartial")}</p>}
              {result.truncated && <p className="sa-note" role="status">{t("agentSkillsTruncated")}</p>}
              {result.skills.length === 0 ? (!result.partial && !result.truncated && <p className="sa-note" role="status">{t("agentSkillsEmpty")}</p>)
              : <ul className="agent-skills-list">{result.skills.map(({ name, source, target, status }) => (
                <li className="agent-skill" key={name}>
                  <div className="agent-skill-head">
                    <h3 tabIndex={-1}><bdi>{name}</bdi></h3>
                    {status === "ready" ? <button className="button" type="button" disabled={linking !== null && linking !== name} aria-disabled={linking === name || undefined}
                      aria-label={t(linking === name ? "agentSkillsLinkingName" : "agentSkillsLinkName").replace("{name}", () => name)}
                      onClick={(event) => void link(name, event.currentTarget)}>{t(linking === name ? "agentSkillsLinking" : "agentSkillsLink")}</button>
                      : <span className="agent-skill-status" data-state={status}>{t(status === "linked" ? "agentSkillsLinked" : "agentSkillsConflict")}</span>}
                  </div>
                  <dl className="agent-skill-paths">
                    <dt>{t("agentSkillsCodex")}</dt><dd><code><bdi>{source}</bdi></code></dd>
                    <dt>{t("agentSkillsClaudeCode")}</dt><dd><code><bdi>{target}</bdi></code></dd>
                  </dl>
                  {status === "conflict" && <p className="sa-note">{t("agentSkillsConflictDetail")}</p>}
                  {linkError === name && <p className="sa-note" role="alert">{t("agentSkillsLinkFailed")}</p>}
                </li>
              ))}</ul>}</>)}
    </section>
  );
}
