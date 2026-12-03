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

it("splits beside and below, steps tabs with ⇧⌘[ ], clears and sends the latest output to the composer", async () => {
  const slots: number[] = [];
  const clearTerminal = vi.fn(async () => {});
  const onSendOutput = vi.fn();
  const data = fixtureData({ openTerminal: (_id, size, onOutput) => { slots.push(size.slot!); onOutput(`out-${size.slot}\r\n`); return { write() {}, resize() {}, close() {} }; }, clearTerminal, closeTerminal: async () => {} });
  const { container } = render(<TerminalPanel data={data} owner="o" threadId="t" folder="/p" onClose={() => {}} onPreview={() => {}} onSendOutput={onSendOutput} />);
  const panel = await screen.findByRole("region", { name: labels.terminal });
  fireEvent.keyDown(panel, { key: "d", metaKey: true });
  expect(slots).toEqual([0, 1]);
  expect(container.querySelector(".terminal-panes")?.getAttribute("data-split")).toBe("horizontal");
  expect(container.querySelectorAll(".terminal-pane")).toHaveLength(2);
  expect(screen.getByRole("button", { name: labels.terminalSplit })).toHaveProperty("disabled", true);
  fireEvent.keyDown(panel, { key: "[", code: "BracketLeft", metaKey: true, shiftKey: true });
  expect(screen.getByRole("tab", { name: labels.terminal + " 1" }).getAttribute("aria-selected")).toBe("true");
  expect(container.querySelectorAll(".terminal-pane")).toHaveLength(2);
  await waitFor(() => {
    fireEvent.click(screen.getByRole("button", { name: labels.terminalSendOutput }));
    expect(onSendOutput).toHaveBeenCalledWith("```console\nout-0\n```");
  });
  fireEvent.click(screen.getByRole("button", { name: labels.terminalClear }));
  await waitFor(() => expect(clearTerminal).toHaveBeenCalledWith("t", 0));
  fireEvent.click(screen.getByRole("tab", { name: labels.terminal + " 2" }));
  fireEvent.click(screen.getByRole("button", { name: labels.terminalCloseTab }));
  await waitFor(() => expect(container.querySelectorAll(".terminal-pane")).toHaveLength(1));
  fireEvent.keyDown(screen.getByRole("region", { name: labels.terminal }), { key: "D", metaKey: true, shiftKey: true });
  await waitFor(() => expect(container.querySelector(".terminal-panes")?.getAttribute("data-split")).toBe("vertical"));
});

it("keeps only valid splits from storage and picks the latest output when nothing is selected", async () => {
  const { readTabs, outputText, stepTab } = await import("../components/terminalTabs");
  localStorage.setItem("k", JSON.stringify({ items: [{ slot: 0, name: "" }, { slot: 2, name: "" }], active: 2, split: { slots: [0, 2], vertical: true } }));
  expect(readTabs("k").split).toEqual({ slots: [0, 2], vertical: true });
  localStorage.setItem("k", JSON.stringify({ items: [{ slot: 0, name: "" }, { slot: 2, name: "" }], active: 2, split: { slots: [0, 5], vertical: true } }));
  expect(readTabs("k").split).toBeNull();
  expect(stepTab([{ slot: 0, name: "" }, { slot: 3, name: "" }], 0, -1)).toBe(3);
  expect(outputText("", ["a", "b ", "", ""], 1)).toBe("b");
  expect(outputText(" picked \n", ["a"])).toBe(" picked");
});
