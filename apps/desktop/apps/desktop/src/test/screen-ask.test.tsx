import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ScreenAskCapture, ScreenAskData, ScreenAskStatus } from "../data/screenAsk";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

// "Ask about a screen" from the window's side: the Settings opt-in, a capture
// landing in a new chat draft, and a denied permission opening the section
// that can fix it.
const en = catalogs.en;
const status = (overrides: Partial<ScreenAskStatus> = {}): ScreenAskStatus => ({
  enabled: false, registered: false, permission: "granted", accelerator: "Control+Option+Command+A", ...overrides,
});

function screenAskBridge(initial: ScreenAskStatus = status()) {
  let current = initial;
  const listeners: { captured?: (capture: ScreenAskCapture) => void; unavailable?: () => void } = {};
  const api: ScreenAskData = {
    status: vi.fn(async () => current),
    enable: vi.fn(async () => { current = { ...current, enabled: true, registered: true }; return current; }),
    disable: vi.fn(async () => { current = { ...current, enabled: false, registered: false }; return current; }),
    openPermissionSettings: vi.fn(async () => {}),
    onCaptured: listener => { listeners.captured = listener; return () => { listeners.captured = undefined; }; },
    onUnavailable: listener => { listeners.unavailable = listener; return () => { listeners.unavailable = undefined; }; },
  };
  return { api, listeners, set current(value: ScreenAskStatus) { current = value; } };
}

async function openScreenAskSection(api: ScreenAskData) {
  render(<App data={fixtureData({ screenAsk: api })} />);
  fireEvent.click(await screen.findByRole("button", { name: en.account }));
  fireEvent.click(await screen.findByRole("tab", { name: en["screenAsk.title"] }));
  return document.querySelector(".settings-pane") as HTMLElement;
}

beforeEach(() => {
  vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: (file: File) => "blob:" + file.name, revokeObjectURL: () => {} }));
  localStorage.setItem("appLanguage", "en");
});

describe("Ask about a screen", () => {
  it("turns the shortcut on and off from Settings", async () => {
    const { api } = screenAskBridge();
    const pane = await openScreenAskSection(api);
    const loaded = async () => within(pane).findByText(en["screenAsk.off"]);
    expect(await loaded()).toBeTruthy();
    expect(pane.textContent).toContain(en["screenAsk.explain"].replace("{shortcut}", "⌃⌥⌘A"));
    fireEvent.click(within(pane).getByRole("button", { name: en["screenAsk.enable"] }));
    await waitFor(() => expect(pane.textContent).toContain(en["screenAsk.on"]));
    expect(api.enable).toHaveBeenCalledOnce();
    fireEvent.click(within(pane).getByRole("button", { name: en["screenAsk.disable"] }));
    await waitFor(() => expect(pane.textContent).toContain(en["screenAsk.off"]));
  });

  it("reports a shortcut conflict held by another app", async () => {
    const { api } = screenAskBridge(status({ enabled: true, registered: false }));
    const pane = await openScreenAskSection(api);
    expect((await within(pane).findByRole("alert")).textContent)
      .toBe(en["screenAsk.conflict"].replace("{shortcut}", "⌃⌥⌘A"));
    fireEvent.click(within(pane).getByRole("button", { name: en["screenAsk.tryAgain"] }));
    await waitFor(() => expect(api.enable).toHaveBeenCalledOnce());
  });

  it("points a denied permission at System Settings", async () => {
    const bridge = screenAskBridge(status({ enabled: true, registered: true, permission: "required" }));
    const { api } = bridge;
    const pane = await openScreenAskSection(api);
    // Wait out the loading note, which shares the status role.
    await within(pane).findByText(en["screenAsk.on"]);
    expect(within(pane).getByRole("status").textContent).toBe(en["screenAsk.permissionRequired"]);
    expect(api.openPermissionSettings).not.toHaveBeenCalled();
    const openSettings = within(pane).getByRole("button", { name: en["screenAsk.systemSettings"] });
    fireEvent.click(openSettings);
    await waitFor(() => expect(api.openPermissionSettings).toHaveBeenCalledOnce());
    await waitFor(() => expect(openSettings.hasAttribute("disabled")).toBe(false));
    bridge.current = status({ enabled: true, registered: true });
    fireEvent.click(within(pane).getByRole("button", { name: en["screenAsk.recheckPermission"] }));
    await waitFor(() => expect(within(pane).queryByRole("status")).toBeNull());
    expect(api.openPermissionSettings).toHaveBeenCalledOnce();
  });

  it("puts a captured screen into a new chat draft, untouched until Send", async () => {
    const { api, listeners } = screenAskBridge(status({ enabled: true, registered: true }));
    const sendChatMessage = vi.fn(async () => { throw new Error("the test never sends"); });
    render(<App data={fixtureData({ screenAsk: api, attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}`, sendChatMessage })} />);
    await waitFor(() => expect(listeners.captured).toBeTypeOf("function"));
    listeners.captured!({ name: "Screen capture.png", bytes: new Uint8Array([8, 8, 8]) });
    const strip = within(await screen.findByRole("list", { name: en.attachments }));
    expect(strip.getByRole("img").getAttribute("alt")).toBe("Screen capture.png");
    // No send, no model call: the capture waits in the draft.
    expect(sendChatMessage).not.toHaveBeenCalled();
    // And it is removable like any draft attachment.
    fireEvent.click(within(strip.getByRole("listitem")).getByRole("button"));
    await waitFor(() => expect(screen.queryByRole("list", { name: en.attachments })).toBeNull());
  });

  it("a capture that could not run opens the section that fixes it", async () => {
    const { api, listeners } = screenAskBridge(status({ enabled: true, registered: true, permission: "required" }));
    render(<App data={fixtureData({ screenAsk: api })} />);
    await waitFor(() => expect(listeners.unavailable).toBeTypeOf("function"));
    listeners.unavailable!();
    const pane = await screen.findByRole("tabpanel", { name: en["screenAsk.title"] });
    await within(pane).findByText(en["screenAsk.on"]);
    expect(within(pane).getByRole("status").textContent).toBe(en["screenAsk.permissionRequired"]);
  });
});
