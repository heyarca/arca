import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

it("finds a project's chats by its displayed title and opens the matching thread", async () => {
  const labels = catalogs.en;
  const at = "2026-11-30T09:00:00Z";
  const thread = (id: string, title: string, projectId: string): ChatThread => ({
    id, title, projectId, createdAt: at, updatedAt: at,
    messages: [{ id: `${id}-reply`, role: "assistant", markdown: `Reply for ${title}`, createdAt: at }],
  });
  render(<App data={fixtureData({
    listProjects: async () => [
      { id: "project-a", title: "Synthetic Orchard", workspaceRoot: "/synthetic/orchard" },
      { id: "project-b", title: "Synthetic Harbor", workspaceRoot: "/synthetic/harbor" },
    ],
    listChatThreads: async () => [thread("a", "Release checklist", "project-a"), thread("b", "Review notes", "project-b")],
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  await list.findByText("Synthetic Orchard");
  await list.findByRole("button", { name: "Release checklist" });
  fireEvent.click(list.getByRole("button", { name: labels.searchChats }));
  fireEvent.change(list.getByRole("searchbox"), { target: { value: "  ORCHARD  " } });
  const match = list.getByRole("button", { name: "Release checklist" });
  expect(list.queryByRole("button", { name: "Review notes" })).toBeNull();
  fireEvent.click(match);
  expect(await screen.findByText("Reply for Release checklist")).toBeTruthy();
  fireEvent.click(list.getByRole("button", { name: labels.closeSearch }));
  expect(list.getByRole("button", { name: "Review notes" })).toBeTruthy();
});
