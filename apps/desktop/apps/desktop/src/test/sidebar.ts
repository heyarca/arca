import { fireEvent, screen, within } from "@testing-library/react";
import { catalogs } from "../strings/catalog";

/** Shows one project's threads, picked from the menu of the Threads heading. */
export async function showProject(title: string, language: keyof typeof catalogs = "en") {
  const labels = catalogs[language];
  const back = screen.queryByRole("button", { name: labels.projectFilterClear });
  if (back) fireEvent.click(back);
  fireEvent.click(await screen.findByRole("button", { name: labels.projects }));
  fireEvent.click(await within(screen.getByRole("menu", { name: labels.projects })).findByRole("menuitem", { name: title }));
}

/** Starts a new chat in a project the way the sidebar offers it: show the project, press +, then show every thread again (the new chat keeps the project). */
export async function newChatInProject(title: string, language: keyof typeof catalogs = "en") {
  const labels = catalogs[language];
  await showProject(title, language);
  fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", title) }));
  fireEvent.click(screen.getByRole("button", { name: labels.projectFilterClear }));
}
