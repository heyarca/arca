import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { TerminalPanel } from "../components/TerminalPanel";
import type { DesktopData, ProjectActions } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
beforeEach(() => {
  localStorage.clear();
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} })) as unknown as typeof window.matchMedia;
  globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
});

const dev = { id: "dev", name: "Dev", command: "pnpm dev", icon: "play", runOnWorktreeCreate: false, previewUrl: "http://localhost:5173", autoOpenPreview: true } as const;
const setup = { id: null, name: "Setup", command: "pnpm install", icon: "configure", runOnWorktreeCreate: true, previewUrl: null, autoOpenPreview: false } as const;

it("runs a saved action in a new tab once its shell attaches and opens its preview", async () => {
  const folders: Array<(cwd: string) => void> = [];
  const runProjectAction = vi.fn(async () => {});
  const onPreview = vi.fn();
  const data: DesktopData = fixtureData({
    openTerminal: (_id, _size, _out, _end, onFolder) => { if (onFolder) folders.push(onFolder); return { write() {}, resize() {}, close() {} }; },
    projectActions: async () => ({ actions: [dev], file: "missing", importable: [] }),
    runProjectAction,
  });
  render(<TerminalPanel data={data} owner="o" threadId="project:p" folder="/p" onClose={() => {}} onPreview={onPreview} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.actions }));
  fireEvent.click(within(screen.getByRole("menu", { name: labels.actions })).getByRole("menuitem", { name: /Dev/ }));
  expect(screen.getByRole("tab", { name: "Dev" }).getAttribute("aria-selected")).toBe("true");
  expect(onPreview).toHaveBeenCalledWith("http://localhost:5173/");
  expect(runProjectAction).not.toHaveBeenCalled();
  folders.at(-1)!("/p");
  await waitFor(() => expect(runProjectAction).toHaveBeenCalledWith("project:p", 1, "dev"));
  folders.at(-1)!("/p");
  expect(runProjectAction).toHaveBeenCalledTimes(1);
});

it("imports t3.json actions and says when the file cannot be read", async () => {
  const imported: ProjectActions = { actions: [{ ...setup, id: "setup" }], file: "valid", importable: [] };
  const importProjectActions = vi.fn(async () => imported);
  const data = fixtureData({
    openTerminal: () => ({ write() {}, resize() {}, close() {} }),
    projectActions: async () => ({ actions: [], file: "valid", importable: [setup] }),
    importProjectActions, runProjectAction: async () => {},
  });
  const { unmount } = render(<TerminalPanel data={data} owner="o" threadId="t" folder="/p" onClose={() => {}} onPreview={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.actions }));
  fireEvent.click(screen.getByRole("menuitem", { name: labels.actionImport.replace("{count}", "1") }));
  await waitFor(() => expect(importProjectActions).toHaveBeenCalledWith("t"));
  // The menu stays open and now lists the saved action.
  const menu = screen.getByRole("menu", { name: labels.actions });
  expect(await within(menu).findByText(labels.actionOnWorktree)).toBeTruthy();
  expect(within(menu).queryByText(/Import/)).toBeNull();
  unmount();
  render(<TerminalPanel data={fixtureData({ openTerminal: () => ({ write() {}, resize() {}, close() {} }),
    projectActions: async () => ({ actions: [], file: "invalid", importable: [] }) })} owner="o" threadId="t" folder="/p" onClose={() => {}} onPreview={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.actions }));
  expect(screen.getByText(labels.actionFileInvalid)).toBeTruthy();
});
