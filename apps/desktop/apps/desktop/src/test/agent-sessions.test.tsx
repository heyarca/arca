import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AgentSessions } from "../components/AgentSessions";
import { LanguageProvider } from "../strings/language";

function view(overrides: Partial<Parameters<typeof AgentSessions>[0]> = {}) {
  HTMLDialogElement.prototype.showModal ??= function () { this.open = true; };
  HTMLDialogElement.prototype.close ??= function () { this.open = false; };
  const api = {
    status: vi.fn(async () => ({ version: "0.1.0", sources: [], available: ["codex", "claude"] })),
    configure: vi.fn(async () => {}),
    search: vi.fn(async () => [{ source: "codex", title: "Release work", excerpt: "Kept locally.", date: "2026-12-17" }]),
  };
  const props = { api, onInsert: vi.fn(), onClose: vi.fn(), ...overrides };
  render(<LanguageProvider><AgentSessions {...props} /></LanguageProvider>);
  return props;
}

describe("AgentSessions", () => {
  it("does not search until a source is explicitly enabled and Search is pressed", async () => {
    const { api } = view();
    await screen.findByText("Bundled reader 0.1.0");
    expect(api.search).not.toHaveBeenCalled();
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "release" } });
    fireEvent.click(screen.getByLabelText("Codex"));
    await waitFor(() => expect(api.configure).toHaveBeenCalledWith(["codex"]));
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    await waitFor(() => expect(api.search).toHaveBeenCalledWith("release"));
  });

  it("inserts an explicitly selected excerpt and never sends it", async () => {
    const { api, onInsert, onClose } = view();
    await screen.findByText("Bundled reader 0.1.0");
    fireEvent.click(screen.getByLabelText("Codex"));
    await waitFor(() => expect(api.configure).toHaveBeenCalled());
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "release" } });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    fireEvent.click(await screen.findByRole("button", { name: "Insert excerpt" }));
    expect(onInsert).toHaveBeenCalledWith("> [Agent session reference: codex · 2026-12-17]\n> Release work\n> Kept locally.");
    expect(onClose).toHaveBeenCalled();
  });
});
