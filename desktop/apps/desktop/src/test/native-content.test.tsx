import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { commands } from "../bindings";
import { MarkdownContent } from "../components/MarkdownContent";
import { desktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const url = "https://fixture.invalid/document";
const code = "print(42)";

it("opens and copies only on explicit activation, through generated commands", async () => {
  const open = vi.spyOn(commands, "openExternalLink").mockResolvedValue({ status: "ok", data: null });
  const copy = vi.spyOn(commands, "copyText").mockResolvedValue({ status: "ok", data: null });
  render(<MarkdownContent variant="chat" data={desktopData} source={`[Test document](${url})

\`\`\`python
${code}
\`\`\``} />);
  expect(open).not.toHaveBeenCalled();
  expect(copy).not.toHaveBeenCalled();
  const link = screen.getByRole("link", { name: "Test document" });
  expect(link.hasAttribute("href")).toBe(false);
  fireEvent.click(link, { metaKey: true });
  expect(open).not.toHaveBeenCalled();
  fireEvent.click(link);
  fireEvent.click(screen.getByRole("button", { name: labels.copyCode }));
  expect(open).toHaveBeenCalledExactlyOnceWith(url);
  expect(copy).toHaveBeenCalledExactlyOnceWith(code);
});

it("shows localized native link and clipboard errors", async () => {
  vi.spyOn(commands, "openExternalLink").mockResolvedValue({ status: "error", error: { kind: "invalidLink" } });
  vi.spyOn(commands, "copyText").mockResolvedValue({ status: "error", error: { kind: "clipboardUnavailable" } });
  render(<MarkdownContent variant="chat" data={desktopData} source={`[Test document](${url})

\`\`\`python
${code}
\`\`\``} />);
  fireEvent.click(screen.getByRole("link", { name: "Test document" }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.invalidLink);
  fireEvent.click(screen.getByRole("button", { name: labels.copyCode }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.clipboardUnavailable);
});
