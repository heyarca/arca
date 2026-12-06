import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Terminal } from "@xterm/xterm";
import { TerminalPanel } from "../components/TerminalPanel";
import { saveTabs, terminalLimit } from "../components/terminalTabs";
import type { DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;

describe("terminal panel tabs", () => {
  beforeEach(() => {
    // Tab ownership and session slots do not depend on xterm's canvas or accessibility tree.
    vi.spyOn(Terminal.prototype, "open").mockImplementation(() => {});
    globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as typeof ResizeObserver;
  });
  it("creates, renames, restores and frees only the selected terminal tab", async () => {
    const openTerminal = vi.fn<NonNullable<DesktopData["openTerminal"]>>(() => ({ write() {}, resize() {}, close() {} }));
    let finishClose!: () => void;
    const closeTerminal = vi.fn(() => new Promise<void>(resolve => { finishClose = resolve; }));
    const data = fixtureData({ openTerminal, closeTerminal });
    const panel = <TerminalPanel data={data} owner="local" threadId="scratch" folder={null} onClose={() => {}} onPreview={() => {}} />;
    const first = render(panel);
    fireEvent.keyDown(screen.getByRole("region", { name: labels.terminal }), { key: "t", metaKey: true });
    expect(openTerminal.mock.calls.map(([, size]) => size.slot)).toEqual([0, 1]);
    fireEvent.click(screen.getByRole("button", { name: labels.terminalRename }));
    const rename = screen.getByRole("textbox", { name: labels.terminalRename });
    fireEvent.change(rename, { target: { value: "Dev server" } });
    fireEvent.submit(rename.closest("form")!);
    first.unmount();
    render(panel);
    expect(screen.getByRole("tab", { selected: true }).textContent).toBe("Dev server");
    expect(openTerminal.mock.calls.at(-1)?.[1]).toMatchObject({ slot: 1, resume: true });
    expect(closeTerminal).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.terminalCloseTab }));
    expect(closeTerminal).toHaveBeenCalledExactlyOnceWith("scratch", 1);
    await act(async () => finishClose());
    expect(screen.queryByRole("tab", { name: "Dev server" })).toBeNull();
    expect(openTerminal.mock.calls.at(-1)?.[1]).toMatchObject({ slot: 0, resume: true });
  });

  it("disables New tab when adding the last available slot", () => {
    saveTabs("arca.terminal.tabs." + JSON.stringify(["local", "scratch"]), {
      active: 0, items: Array.from({ length: terminalLimit - 1 }, (_, slot) => ({ slot, name: "" })),
    });
    const data = fixtureData({ openTerminal: () => ({ write() {}, resize() {}, close() {} }) });
    render(<TerminalPanel data={data} owner="local" threadId="scratch" folder={null} onClose={() => {}} onPreview={() => {}} />);
    const add = screen.getByRole("button", { name: labels.terminalNew });
    fireEvent.click(add);
    expect(screen.getAllByRole("tab")).toHaveLength(terminalLimit);
    expect(add.hasAttribute("disabled")).toBe(true);
  });
});
