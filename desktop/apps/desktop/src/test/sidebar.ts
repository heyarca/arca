import { fireEvent, screen } from "@testing-library/react";
import { catalogs } from "../strings/catalog";

/**
 * Starts a new chat in a project the way the sidebar offers it: tap the project's chip, press + on its
 * row, then tap All so the rest of the list shows again (the new chat keeps the project).
 */
export async function newChatInProject(title: string, language: keyof typeof catalogs = "en") {
  const labels = catalogs[language];
  const chip = await screen.findByRole("button", { name: title });
  if (chip.getAttribute("aria-pressed") !== "true") fireEvent.click(chip);
  fireEvent.click(await screen.findByRole("button", { name: labels.newChatInProject.replace("{project}", title) }));
  fireEvent.click(screen.getByRole("button", { name: labels.projectFilterAll }));
}
