import { useEffect, useId, useRef, useState } from "react";
import type { AgentSkillLinks, ChatProject, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";

type Props = {
  api: DesktopData["agentSkillLinks"];
  projects: ChatProject[];
  initialProjectId?: string;
  focus?: boolean;
};

type Preview = { projectId: string; result: AgentSkillLinks | "error" };

export function AgentSkills({ api, projects, initialProjectId, focus }: Props) {
  const { t } = useLanguage();
  const headingId = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const [selected, setSelected] = useState(initialProjectId ?? "");
  const projectId = projects.some((project) => project.id === selected) ? selected : "";
  const [preview, setPreview] = useState<Preview | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [linking, setLinking] = useState<string | null>(null);
  const [linkError, setLinkError] = useState<string | null>(null);
  const result = preview?.projectId === projectId ? preview.result : null;

  // `/agent-skills` brings the section into view once its preview is in, since the rows set the page height.
  const reveal = useRef(Boolean(focus));
  const settled = !selected || (projectId ? result !== null : projects.length > 0);
  useEffect(() => {
    if (!reveal.current || !settled || !heading.current) return;
    reveal.current = false;
    heading.current.focus({ preventScroll: true });
    heading.current.scrollIntoView?.({ block: "start" });
  }, [settled]);

  useEffect(() => {
    if (!api || !projectId) return;
    let current = true;
    void Promise.resolve().then(() => api.preview(projectId)).then(
      (result) => { if (current) setPreview({ projectId, result }); },
      () => { if (current) setPreview({ projectId, result: "error" }); },
    );
    return () => { current = false; };
  }, [api, projectId, attempt]);

  async function link(name: string) {
    if (!api || !projectId || linking !== null) return;
    setLinking(name);
    setLinkError(null);
    try {
      setPreview({ projectId, result: await api.link(projectId, name) });
    } catch {
      setLinkError(name);
    } finally {
      setLinking(null);
    }
  }

  return (
    <section className="world-agent-skills" aria-labelledby={headingId}>
      <div className="world-agent-skills-header">
        <div>
          <h3 ref={heading} id={headingId} tabIndex={-1}>{t("worldAgentSkills")}</h3>
          {api && <p className="connect-note">{t("worldAgentSkillsDetail")}</p>}
        </div>
        {api && projects.length > 0 && <label className="world-agent-skills-project">
          {t("worldAgentSkillsProject")}
          <select value={projectId} disabled={linking !== null} onChange={(event) => {
            setSelected(event.currentTarget.value);
            setPreview(null);
            setLinkError(null);
          }}>
            <option value="">{t("worldAgentSkillsChooseProject")}</option>
            {projects.map(({ id, title }) => <option key={id} value={id}>{title}</option>)}
          </select>
        </label>}
      </div>
      {!api ? <p className="connect-note">{t("worldAgentSkillsUnavailable")}</p>
        : projects.length === 0 ? <p className="connect-note">{t("worldAgentSkillsNoProjects")}</p>
          : projectId && (result === null ? <p className="connect-note" role="status">{t("worldAgentSkillsLoading")}</p>
            : result === "error" ? <div className="world-agent-skills-error">
              <p className="connect-note" role="alert">{t("worldAgentSkillsPreviewFailed")}</p>
              <button className="world-try" type="button" onClick={() => {
                setPreview(null);
                setAttempt((value) => value + 1);
              }}>{t("tryAgain")}</button>
            </div> : result.skills.length === 0 ? <p className="connect-note" role="status">{t("worldAgentSkillsEmpty")}</p>
              : <ul className="world-agent-skills-list">{result.skills.map(({ name, source, target, status }) => (
                <li className="world-agent-skill" key={name}>
                  <div className="world-agent-skill-head">
                    <h4><bdi>{name}</bdi></h4>
                    {status === "ready" ? <button className="world-try" type="button" disabled={linking !== null}
                      aria-label={t(linking === name ? "worldAgentSkillsLinkingName" : "worldAgentSkillsLinkName").replace("{name}", () => name)}
                      onClick={() => void link(name)}>{t(linking === name ? "worldAgentSkillsLinking" : "worldAgentSkillsLink")}</button>
                      : <span className="world-agent-skill-status" data-state={status}>{t(status === "linked" ? "worldAgentSkillsLinked" : "worldAgentSkillsConflict")}</span>}
                  </div>
                  <dl className="world-agent-skill-paths">
                    <dt>{t("worldAgentSkillsCodex")}</dt><dd><code><bdi>{source}</bdi></code></dd>
                    <dt>{t("worldAgentSkillsClaudeCode")}</dt><dd><code><bdi>{target}</bdi></code></dd>
                  </dl>
                  {status === "conflict" && <p className="connect-note">{t("worldAgentSkillsConflictDetail")}</p>}
                  {linkError === name && <p className="connect-note" role="alert">{t("worldAgentSkillsLinkFailed")}</p>}
                </li>
              ))}</ul>)}
    </section>
  );
}
