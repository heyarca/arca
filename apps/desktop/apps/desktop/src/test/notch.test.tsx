import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { NotchData, SystemData } from "../data/admin";
import type { LocalMeetings } from "../data/localMeetings";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";
import type { NotchTalkPhase } from "../data/admin";
import type { TalkServices } from "../components/talk/session";

vi.mock("../components/talk/microphone", () => ({ microphone: vi.fn(async () => async () => {}) }));

// Arca in the notch, from the window's side: the Settings switch, files dropped on the notch landing
// in the main chat, and a meeting row opening that recording.
const en = catalogs.en;

function notchBridge() {
  let enabled = true;
  const listeners: { meeting?: (id: string) => void; attach?: (files: { name: string; bytes: Uint8Array<ArrayBuffer> }[]) => void;
    talk?: (on: boolean) => void; actions?: () => void } = {};
  const notch: NotchData = {
    enabled: async () => enabled,
    setEnabled: vi.fn(async (on: boolean) => { enabled = on; return on; }),
    onOpenMeeting: listener => { listeners.meeting = listener; return () => { listeners.meeting = undefined; }; },
    onAttach: listener => { listeners.attach = listener; return () => { listeners.attach = undefined; }; },
    setMain: vi.fn<(id: string | null) => void>(),
    setTalkPhase: vi.fn<(phase: NotchTalkPhase) => void>(),
    onTalk: listener => { listeners.talk = listener; return () => { listeners.talk = undefined; }; },
    onOpenActions: listener => { listeners.actions = listener; return () => { listeners.actions = undefined; }; },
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

  const at = "2026-12-04T09:00:00Z";
  const thread = (id: string, title: string) => ({ id, title, createdAt: at, updatedAt: at,
    messages: [{ id: `${id}-m`, role: "assistant" as const, markdown: `Body of ${title}`, createdAt: at }] });
  const dropped = [{ name: "shot.png", bytes: new Uint8Array([1, 2, 3]) }, { name: "notes.pdf", bytes: new Uint8Array([4]) }];
  const expectDropped = async () => {
    const strip = within(await screen.findByRole("list", { name: en.attachments }));
    expect(strip.getByRole("img").getAttribute("alt")).toBe("shot.png");
    expect(strip.getByText("notes.pdf")).toBeTruthy();
  };

  it("puts files dropped on the notch into the main chat's composer, from any place", async () => {
    const { system, listeners } = notchBridge();
    render(<App data={fixtureData({ system, attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}`,
      listChatThreads: async () => [thread("side", "Weekend plan"), thread("main", "Main control")] })} />);
    await screen.findByRole("button", { name: "Weekend plan" });
    await act(async () => listeners.attach!(dropped));
    expect(await screen.findByText("Body of Main control")).toBeTruthy();
    await expectDropped();
  });

  it("puts them into the composer that starts the main chat before there is one", async () => {
    const { system, listeners } = notchBridge();
    render(<App data={fixtureData({ system, attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}` })} />);
    await waitFor(() => expect(listeners.attach).toBeTypeOf("function"));
    await act(async () => listeners.attach!(dropped));
    await expectDropped();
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

  it("tells the notch the main chat and runs its Talk against it", async () => {
    const { notch, system, listeners } = notchBridge();
    const main = "a".repeat(64);
    const talk: TalkServices = {
      prepare: vi.fn(async () => {}), openChat: vi.fn(async () => ({ id: "voice" })), closeChat: vi.fn(async () => {}),
      voiceTurn: vi.fn(async () => "done" as const), recognize: vi.fn(async () => ({ text: "", language: "en" })),
      speak: vi.fn(async () => {}), stopVoice: vi.fn(async () => {}), onSpeaking: () => () => {},
    };
    const listChatThreads = async () => [
      { id: "b".repeat(64), title: "Fix login", createdAt: "2026-12-04T10:00:00Z", updatedAt: "2026-12-04T10:00:00Z", messages: [] },
      { id: main, title: "메인 관제", createdAt: "2026-12-04T09:00:00Z", updatedAt: "2026-12-04T09:00:00Z", messages: [], provider: "codex", model: "gpt-6.2-sol" },
    ];
    render(<App data={fixtureData({ system, talk, listChatThreads })} />);
    await waitFor(() => expect(notch.setMain).toHaveBeenLastCalledWith(main));
    await waitFor(() => expect(listeners.talk).toBeTypeOf("function"));
    listeners.talk!(true);
    await waitFor(() => expect(notch.setTalkPhase).toHaveBeenLastCalledWith("listening"));
    expect(talk.openChat).toHaveBeenCalledWith({ provider: "codex", model: "gpt-6.2-sol" });
    listeners.talk!(false);
    await waitFor(() => expect(notch.setTalkPhase).toHaveBeenLastCalledWith("idle"));
    expect(talk.closeChat).toHaveBeenCalledWith("voice");
  });

  it("says Talk is unavailable when this build has no voice", async () => {
    const { notch, system, listeners } = notchBridge();
    render(<App data={fixtureData({ system })} />);
    await waitFor(() => expect(listeners.talk).toBeTypeOf("function"));
    listeners.talk!(true);
    expect(notch.setTalkPhase).toHaveBeenLastCalledWith("error");
  });

  it("opens the agent's main chat for a to-do clicked in the notch, from any place", async () => {
    const { system, listeners } = notchBridge();
    render(<App data={fixtureData({ system, listChatThreads: async () => [thread("side", "Weekend plan"), thread("main", "Main control")] })} />);
    await screen.findByRole("button", { name: "Weekend plan" });
    fireEvent.click(screen.getByRole("button", { name: en.notetaker }));
    await act(async () => listeners.actions!());
    expect(await screen.findByText("Body of Main control")).toBeTruthy();
  });
});
