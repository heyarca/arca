import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { PreviewPanel } from "../components/PreviewPanel";
import { fixtureData } from "./fixtures";

it("opens the current preview in the system browser when the user clicks Open in browser", () => {
  const openMarkdownLink = vi.fn(async () => {});
  const current = "http://localhost:3000/docs";
  render(<PreviewPanel initial={current} data={fixtureData({ openMarkdownLink })} onClose={() => {}} />);
  expect(openMarkdownLink).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Open in browser" }));
  expect(openMarkdownLink).toHaveBeenCalledExactlyOnceWith(current);
});
