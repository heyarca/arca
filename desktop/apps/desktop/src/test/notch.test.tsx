import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { NotchData, SystemData } from "../data/admin";
import type { LocalMeetings } from "../data/localMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

// Arca in the notch, from the window's side: the Settings switch, files dropped on the notch landing
// in a new chat, and a meeting row opening that recording.
const en = catalogs.en;

function notchBridge() {
  let enabled = true;
  const listeners: { meeting?: (id: string) => void; attach?: (files: { name: string; bytes: Uint8Array<ArrayBuffer> }[]) => void } = {};
  const notch: NotchData = {
    enabled: async () => enabled,
    setEnabled: vi.fn(async (on: boolean) => { enabled = on; return on; }),
    onOpenMeeting: listener => { listeners.meeting = listener; return () => { listeners.meeting = undefined; }; },
    onAttach: listener => { listeners.attach = listener; return () => { listeners.attach = undefined; }; },
  };
  const system: SystemData = { openLogs: async () => {}, loginItem: async () => false, setLoginItem: async open => open, notch,
    updates: { status: async () => ({ version: "0.1.0", feed: false, auto: false, state: "latest" as const, checkedAt: null }),
      check: async () => ({ version: "0.1.0", feed: false, auto: false, state: "latest" as const, checkedAt: null }),
      setAuto: async auto => ({ version: "0.1.0", feed: false, auto, state: "latest" as const, checkedAt: null }) } };
  return { notch, system, listeners };
}

describe("Arca in the notch", () => {
  beforeEach(() => {
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: (file: File) => "blob:" + file.name, revokeObjectURL: () => {} }));
  });

  it("turns off and on from General settings", async () => {
    const { notch, system } = notchBridge();
    render(<App data={fixtureData({ system })} />);
    fireEvent.click(await screen.findByRole("button", { name: en.account }));
    fireEvent.click(await screen.findByRole("tab", { name: en.saGeneral }));
    const toggle = (await screen.findByRole("switch", { name: en.saNotch })) as HTMLInputElement;
    await waitFor(() => expect(toggle.checked).toBe(true));
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle.checked).toBe(false));
    expect(notch.setEnabled).toHaveBeenCalledWith(false);
  });

  it("puts files dropped on the notch into a new chat", async () => {
    const { system, listeners } = notchBridge();
    render(<App data={fixtureData({ system, attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}` })} />);
    await waitFor(() => expect(listeners.attach).toBeTypeOf("function"));
    listeners.attach!([{ name: "shot.png", bytes: new Uint8Array([1, 2, 3]) }, { name: "notes.pdf", bytes: new Uint8Array([4]) }]);
    const strip = within(await screen.findByRole("list", { name: en.attachments }));
    expect(strip.getByRole("img").getAttribute("alt")).toBe("shot.png");
    expect(strip.getByText("notes.pdf")).toBeTruthy();
  });

  it("opens a meeting clicked in the notch", async () => {
    const { system, listeners } = notchBridge();
    const detail = vi.fn<LocalMeetings["detail"]>(() => new Promise(() => {}));
    const localMeetings: LocalMeetings = { list: async () => ({ meetings: [], promises: [] }), detail, import: vi.fn(), retry: vi.fn(),
      automatic: async () => false, setAutomatic: async on => on };
    render(<App data={fixtureData({ system, localMeetings })} />);
    await waitFor(() => expect(listeners.meeting).toBeTypeOf("function"));
    listeners.meeting!("0f8fad5b-d9cb-469f-a165-70867728950e");
    await waitFor(() => expect(detail).toHaveBeenCalledWith("0f8fad5b-d9cb-469f-a165-70867728950e"));
  });
});
