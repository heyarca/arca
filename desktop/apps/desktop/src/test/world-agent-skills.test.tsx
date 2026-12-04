import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AgentSkills } from "../components/AgentSkills";
import type { AgentSkillLinks, DesktopData } from "../data/contract";
import { useChat } from "../data/useChat";
import { World } from "../screens/World";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const t = catalogs.en;
const projects = [
  { id: "paper", title: "Paper", workspaceRoot: "/fixture/paper" },
  { id: "ink", title: "Ink", workspaceRoot: "/fixture/ink" },
];
const skill = (name: string, status: AgentSkillLinks["skills"][number]["status"] = "ready") => ({
  name, source: `.agents/skills/${name}`, target: `.claude/skills/${name}`, status,
});

function TestWorld({ data, focusAgentSkills, initialSkillProjectId }: {
  data: DesktopData; focusAgentSkills?: boolean; initialSkillProjectId?: string;
}) {
  const chat = useChat(data);
  return <World data={data} chat={chat} onTry={() => {}} focusAgentSkills={focusAgentSkills} initialSkillProjectId={initialSkillProjectId} />;
}

function section() {
  return within(screen.getByRole("region", { name: t.worldAgentSkills }));
}

async function picker() {
  return await screen.findByRole<HTMLSelectElement>("combobox", { name: t.worldAgentSkillsProject });
}

describe("World Agent Skills", () => {
  it("preselects the chat project, previews paths, and links only the chosen ready skill", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format"), skill("lint", "linked"), skill("proofread", "conflict")] }));
    let finishLink!: (result: AgentSkillLinks) => void;
    const link = vi.fn(() => new Promise<AgentSkillLinks>((resolve) => { finishLink = resolve; }));
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<TestWorld data={data} initialSkillProjectId="ink" />);

    const select = await picker();
    expect(select.value).toBe("ink");
    const button = await section().findByRole<HTMLButtonElement>("button", { name: "Link format" });
    expect(section().getByText(".agents/skills/format")).toBeTruthy();
    expect(section().getByText(".claude/skills/format")).toBeTruthy();
    expect(section().getByText(t.worldAgentSkillsLinked)).toBeTruthy();
    expect(section().getByText(t.worldAgentSkillsConflict)).toBeTruthy();
    expect(section().getByText(t.worldAgentSkillsConflictDetail)).toBeTruthy();
    expect(section().getAllByRole("button")).toEqual([button]);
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
    expect(await section().findByText(t.worldAgentSkillsTruncated)).toBeTruthy();
    expect(section().queryByText(t.worldAgentSkillsPartial)).toBeNull();
  });

  it("does not claim an incomplete empty catalog has no skills", async () => {
    const preview = vi.fn(async () => ({ skills: [], partial: true, truncated: false }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={projects} initialProjectId="ink" />);
    expect(await section().findByText(t.worldAgentSkillsPartial)).toBeTruthy();
    expect(section().queryByText(t.worldAgentSkillsEmpty)).toBeNull();
  });

  it("shows the selected workspace and distinguishes projects with duplicate titles", async () => {
    const similar = [projects[0]!, { ...projects[1]!, title: "Paper" }];
    const preview = vi.fn(async () => ({ skills: [] }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={similar} />);
    const select = await picker();
    expect(within(select).getByRole("option", { name: /Paper.*\/fixture\/paper/ })).toBeTruthy();
    expect(within(select).getByRole("option", { name: /Paper.*\/fixture\/ink/ })).toBeTruthy();
    fireEvent.change(select, { target: { value: "ink" } });
    const pathId = select.getAttribute("aria-describedby");
    expect(document.getElementById(pathId ?? "")?.textContent).toBe("/fixture/ink");
    expect(await section().findByText(t.worldAgentSkillsEmpty)).toBeTruthy();
    expect(preview).toHaveBeenCalledExactlyOnceWith("ink");
  });

  it("leaves project selection blank on a normal visit and ignores an old project's preview", async () => {
    let finishPaper!: (result: AgentSkillLinks) => void;
    const paper = new Promise<AgentSkillLinks>((resolve) => { finishPaper = resolve; });
    const preview = vi.fn((id: string) => id === "paper" ? paper : Promise.resolve({ skills: [] }));
    const link = vi.fn();
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<TestWorld data={data} />);
    const select = await picker();
    expect(select.value).toBe("");
    expect(preview).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(document.body);

    fireEvent.change(select, { target: { value: "paper" } });
    await waitFor(() => expect(preview).toHaveBeenCalledWith("paper"));
    fireEvent.change(select, { target: { value: "ink" } });
    expect(await section().findByText(t.worldAgentSkillsEmpty)).toBeTruthy();
    await act(async () => finishPaper({ skills: [skill("paper-skill")] }));
    expect(section().queryByText("paper-skill")).toBeNull();
    expect(section().getByText(t.worldAgentSkillsEmpty)).toBeTruthy();
    expect(link).not.toHaveBeenCalled();
  });

  it("shows preview and link failures with an explicit way to retry", async () => {
    const preview = vi.fn(async () => ({ skills: [skill("format")] })).mockRejectedValueOnce(new Error("read failed"));
    const link = vi.fn(async () => ({ skills: [skill("format", "linked")] })).mockRejectedValueOnce(new Error("write failed"));
    const data = fixtureData({ agentSkillLinks: { preview, link }, listProjects: async () => projects });
    render(<TestWorld data={data} initialSkillProjectId="paper" />);
    expect((await section().findByRole("alert")).textContent).toBe(t.worldAgentSkillsPreviewFailed);
    expect(link).not.toHaveBeenCalled();
    fireEvent.click(section().getByRole("button", { name: t.tryAgain }));
    const button = await section().findByRole("button", { name: "Link format" });
    fireEvent.click(button);
    expect((await section().findByRole("alert")).textContent).toBe(t.worldAgentSkillsLinkFailed);
    fireEvent.click(button);
    expect(await section().findByText(t.worldAgentSkillsLinked)).toBeTruthy();
    expect(preview.mock.calls).toHaveLength(2);
    expect(link.mock.calls).toHaveLength(2);
  });

  it("brings the section into view only once the requested project's skills are listed", async () => {
    const scroll = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scroll;
    try {
      let finish!: (result: AgentSkillLinks) => void;
      const preview = vi.fn(() => new Promise<AgentSkillLinks>((resolve) => { finish = resolve; }));
      render(<AgentSkills api={{ preview, link: vi.fn() }} projects={projects} focus initialProjectId="ink" />);
      await waitFor(() => expect(preview).toHaveBeenCalledWith("ink"));
      expect(scroll).not.toHaveBeenCalled();
      await act(async () => finish({ skills: [skill("format")] }));
      const heading = section().getByRole("heading", { name: t.worldAgentSkills });
      expect(scroll).toHaveBeenCalledOnce();
      expect(scroll.mock.contexts[0]).toBe(heading);
      expect(document.activeElement).toBe(heading);
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  it("does not move focus away from a control used while the preview loads", async () => {
    let finish!: (result: AgentSkillLinks) => void;
    const preview = vi.fn(() => new Promise<AgentSkillLinks>((resolve) => { finish = resolve; }));
    render(<AgentSkills api={{ preview, link: vi.fn() }} projects={projects} focus initialProjectId="ink" />);
    const select = await picker();
    select.focus();
    await waitFor(() => expect(preview).toHaveBeenCalledWith("ink"));
    await act(async () => finish({ skills: [] }));
    expect(document.activeElement).toBe(select);
  });

  it("focuses the panel when requested without showing actions on an unsupported host", async () => {
    const data = fixtureData({ listProjects: async () => projects });
    render(<TestWorld data={data} focusAgentSkills />);
    const heading = section().getByRole("heading", { name: t.worldAgentSkills });
    expect(document.activeElement).toBe(heading);
    expect(section().getByText(t.worldAgentSkillsUnavailable)).toBeTruthy();
    expect(section().queryByRole("combobox")).toBeNull();
    expect(section().queryByRole("button")).toBeNull();
    await screen.findByRole("progressbar");
  });
});
