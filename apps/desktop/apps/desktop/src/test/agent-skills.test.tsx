import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AgentSkills, AgentSkillsPage } from "../components/AgentSkills";
import type { AgentSkillLinks } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";
import { findSelectTrigger, pickOption, querySelectTrigger, selectOptions, selectValue } from "./select";

const t = catalogs.en;
const projects = [
  { id: "paper", title: "Paper", workspaceRoot: "/fixture/paper" },
  { id: "ink", title: "Ink", workspaceRoot: "/fixture/ink" },
];
const skill = (name: string, status: AgentSkillLinks["skills"][number]["status"] = "ready") => ({
  name, source: `.agents/skills/${name}`, target: `.claude/skills/${name}`, status,
});

function section() {
  return within(screen.getByRole("region", { name: t.agentSkills }));
}

function picker() {
  return findSelectTrigger(t.agentSkillsProject);
}

describe("Agent Skills", () => {
  it("preselects the chat project, previews paths, and links only the chosen ready skill", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format"), skill("lint", "linked"), skill("proofread", "conflict")] }));
    let finishLink!: (result: AgentSkillLinks) => void;
    const link = vi.fn(() => new Promise<AgentSkillLinks>((resolve) => { finishLink = resolve; }));
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<AgentSkillsPage data={data} initialProjectId="ink" />);

    const select = await picker();
    expect(selectValue(select)).toBe("ink");
    const button = await section().findByRole<HTMLButtonElement>("button", { name: "Link format" });
    expect(section().getByText(".agents/skills/format")).toBeTruthy();
    expect(section().getByText(".claude/skills/format")).toBeTruthy();
    expect(section().getByText(t.agentSkillsLinked)).toBeTruthy();
    expect(section().getByText(t.agentSkillsConflict)).toBeTruthy();
    expect(section().getByText(t.agentSkillsConflictDetail)).toBeTruthy();
    expect(section().getAllByRole("button")).toEqual([select, button]);
    expect(preview).toHaveBeenCalledExactlyOnceWith("ink");
    expect(link).not.toHaveBeenCalled();

    button.focus();
    fireEvent.click(button);
    fireEvent.click(button);
    expect(link).toHaveBeenCalledExactlyOnceWith("ink", "format");
    expect(select.disabled).toBe(true);
    await act(async () => finishLink({ skills: [skill("format", "linked"), skill("proofread", "conflict")] }));
    expect(section().queryByRole("button", { name: "Link format" })).toBeNull();
    expect(select.disabled).toBe(false);
    expect(document.activeElement).toBe(section().getByRole("heading", { name: "format" }));
    expect(section().getByText("format linked").closest('[aria-live="polite"]')).not.toBeNull();
  });

  it("preserves other rows when a link refresh is partial", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format"), skill("lint")] }));
    const link = vi.fn(async () => ({ skills: [skill("format", "linked")], partial: true, truncated: false }));
    render(<AgentSkills api={{ preview, link }} projects={projects} initialProjectId="ink" />);
    fireEvent.click(await section().findByRole("button", { name: "Link format" }));
    expect(await section().findByText("format linked")).toBeTruthy();
    expect(section().getByText("lint")).toBeTruthy();
    expect(section().getByText(/could not refresh all skills/i)).toBeTruthy();
  });

  it("reports truncation separately from partial refresh", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format")], partial: false, truncated: true }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={projects} initialProjectId="ink" />);
    expect(await section().findByText(t.agentSkillsTruncated)).toBeTruthy();
    expect(section().queryByText(t.agentSkillsPartial)).toBeNull();
  });

  it("does not claim an incomplete empty catalog has no skills", async () => {
    const preview = vi.fn(async () => ({ skills: [], partial: true, truncated: false }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={projects} initialProjectId="ink" />);
    expect(await section().findByText(t.agentSkillsPartial)).toBeTruthy();
    expect(section().queryByText(t.agentSkillsEmpty)).toBeNull();
  });

  it("shows the selected workspace and distinguishes projects with duplicate titles", async () => {
    const similar = [projects[0]!, { ...projects[1]!, title: "Paper" }];
    const preview = vi.fn(async () => ({ skills: [] }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={similar} />);
    const select = await picker();
    const options = selectOptions(t.agentSkillsProject);
    expect(options.some((name) => /Paper.*\/fixture\/paper/.test(name))).toBe(true);
    expect(options.some((name) => /Paper.*\/fixture\/ink/.test(name))).toBe(true);
    pickOption(t.agentSkillsProject, /Paper.*\/fixture\/ink/);
    const pathId = select.getAttribute("aria-describedby");
    expect(document.getElementById(pathId ?? "")?.textContent).toBe("/fixture/ink");
    expect(await section().findByText(t.agentSkillsEmpty)).toBeTruthy();
    expect(preview).toHaveBeenCalledExactlyOnceWith("ink");
  });

  it("leaves project selection blank on a normal visit and ignores an old project's preview", async () => {
    let finishPaper!: (result: AgentSkillLinks) => void;
    const paper = new Promise<AgentSkillLinks>((resolve) => { finishPaper = resolve; });
    const preview = vi.fn((id: string) => id === "paper" ? paper : Promise.resolve({ skills: [] }));
    const link = vi.fn();
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<AgentSkillsPage data={data} />);
    const select = await picker();
    expect(selectValue(select)).toBe("");
    expect(select.textContent).toBe(t.agentSkillsChooseProject);
    expect(preview).not.toHaveBeenCalled();

    pickOption(t.agentSkillsProject, "Paper");
    await waitFor(() => expect(preview).toHaveBeenCalledWith("paper"));
    pickOption(t.agentSkillsProject, "Ink");
    expect(await section().findByText(t.agentSkillsEmpty)).toBeTruthy();
    await act(async () => finishPaper({ skills: [skill("paper-skill")] }));
    expect(section().queryByText("paper-skill")).toBeNull();
    expect(section().getByText(t.agentSkillsEmpty)).toBeTruthy();
    expect(link).not.toHaveBeenCalled();
  });

  it("shows preview and link failures with an explicit way to retry", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format")] })).mockRejectedValueOnce(new Error("read failed"));
    const link = vi.fn(async () => ({ skills: [skill("format", "linked")] })).mockRejectedValueOnce(new Error("write failed"));
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<AgentSkillsPage data={data} initialProjectId="paper" />);
    await picker();
    expect((await section().findByRole("alert")).textContent).toBe(t.agentSkillsPreviewFailed);
    expect(link).not.toHaveBeenCalled();
    fireEvent.click(section().getByRole("button", { name: t.tryAgain }));
    const button = await section().findByRole("button", { name: "Link format" });
    fireEvent.click(button);
    expect((await section().findByRole("alert")).textContent).toBe(t.agentSkillsLinkFailed);
    fireEvent.click(button);
    expect(await section().findByText(t.agentSkillsLinked)).toBeTruthy();
    expect(preview.mock.calls).toHaveLength(2);
    expect(link.mock.calls).toHaveLength(2);
  });

  it("offers retry when the project list fails without attempting a link", async () => {
    const listProjects = vi.fn(async () => projects).mockRejectedValueOnce(new Error("offline"));
    const preview = vi.fn(async () => ({ skills: [skill("format")] }));
    const link = vi.fn();
    render(<AgentSkillsPage data={fixtureData({ listProjects, agentSkillLinks: { preview, link } })} initialProjectId="ink" />);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByText(t.agentSkillsNoProjects)).toBeNull();
    expect(preview).not.toHaveBeenCalled();
    expect(link).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: t.tryAgain }));
    expect(await screen.findByRole("button", { name: "Link format" })).toBeTruthy();
    expect(preview).toHaveBeenCalledExactlyOnceWith("ink");
    expect(link).not.toHaveBeenCalled();
  });

  it("offers no picker or actions on a host that cannot link skills", () => {
    render(<AgentSkills api={undefined} projects={projects} />);
    expect(section().getByText(t.agentSkillsUnavailable)).toBeTruthy();
    expect(querySelectTrigger(t.agentSkillsProject, section())).toBeNull();
    expect(section().queryByRole("button")).toBeNull();
  });
});
