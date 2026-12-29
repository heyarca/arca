// Gmail, Google Calendar and Slack connect the same way everywhere: one state machine, one card.
// Synthetic accounts only: nothing here reaches a daemon, a browser or a real sign-in.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ChatConnect } from "../components/connections/ChatConnect";
import { ConnectionCard } from "../components/connections/ConnectionCard";
import { ConnectionsPage } from "../components/connections/ConnectionsPage";
import { words } from "../components/connections/words";
import { first, readConnect, step, WAIT_MS, type AppId, type Card, type ConnectionsData, type Verdict } from "../data/connections";
import type { ChatMessage, ChatThread } from "../data/contract";
import { LanguageProvider } from "../strings/language";
import { fixtureData, startOnAgent } from "./fixtures";

const en = words.en;
const verdict = (more: Partial<Verdict> = {}): Verdict => ({ toolkit: "GOOGLECALENDAR", state: "notConnected", otherAccounts: 0, canConnect: true, ...more });
const waiting: Card = { ...first, phase: "waiting", canConnect: true };

describe("the state machine", () => {
  it("shows connected only for a verdict that proves a read, and only the move from waiting resumes a request", () => {
    expect(step(first, { type: "verdict", verdict: verdict({ state: "connected", account: "owner@example.com" }) }))
      .toMatchObject({ phase: "connected", account: "owner@example.com", justConnected: false });
    expect(step(waiting, { type: "verdict", verdict: verdict({ state: "connected" }) })).toMatchObject({ phase: "connected", justConnected: true });
    // Already connected and read again: nothing new happened.
    const connected = step(waiting, { type: "verdict", verdict: verdict({ state: "connected" }) });
    expect(step(connected, { type: "verdict", verdict: verdict({ state: "connected" }) }).justConnected).toBe(false);
  });

  it("keeps waiting through 'not yet', 'pending' and a network blip, and ends on a decline or a refusal", () => {
    for (const quiet of [verdict(), verdict({ reason: "pending" }), verdict({ state: "failed", reason: "offline" }), verdict({ state: "failed", reason: "unavailable" })]) {
      expect(step(waiting, { type: "verdict", verdict: quiet }).phase).toBe("waiting");
    }
    expect(step(waiting, { type: "verdict", verdict: verdict({ state: "failed", reason: "declined" }) })).toMatchObject({ phase: "failed", reason: "declined" });
    expect(step(waiting, { type: "verdict", verdict: verdict({ state: "attention", reason: "refused" }) })).toMatchObject({ phase: "attention", reason: "refused" });
  });

  it("ends the wait when the page never finishes, and cancel goes back to not connected", () => {
    expect(step(waiting, { type: "timeout" })).toMatchObject({ phase: "failed", reason: "closed" });
    expect(step({ ...first, phase: "notConnected" }, { type: "timeout" }).phase).toBe("notConnected");
    expect(step(waiting, { type: "cancel" }).phase).toBe("notConnected");
    expect(step({ ...first, phase: "connected", account: "a@b.co" }, { type: "removed" })).toMatchObject({ phase: "notConnected", account: undefined });
    expect(step(first, { type: "openFailed", reason: "signedOut" })).toMatchObject({ phase: "failed", reason: "signedOut" });
  });

  it("a card that shows an answer keeps it while the next read runs", () => {
    const connected: Card = { ...first, phase: "connected" };
    expect(step(connected, { type: "checking" })).toBe(connected);
    expect(step(waiting, { type: "checking" })).toBe(waiting);
    expect(step({ ...first, phase: "failed" }, { type: "checking" }).phase).toBe("checking");
  });
});

describe("the chat's connect block", () => {
  it("reads a closing block, and only an app Arca knows", () => {
    const sentence = "I need your calendar for that.";
    expect(readConnect(`${sentence}\n\n\`\`\`arca-connect\n{"app": "GOOGLECALENDAR"}\n\`\`\``)).toEqual({ markdown: sentence, app: "GOOGLECALENDAR" });
    expect(readConnect(`${sentence}\n\n\`\`\`arca-connect\n{"app": "BANK"}\n\`\`\``)).toEqual({ markdown: sentence, app: undefined });
    expect(readConnect(`${sentence}\n\n\`\`\`arca-connect\nnot json\n\`\`\``)?.app).toBeUndefined();
    expect(readConnect(sentence)).toBeNull();
    // While it arrives, the sentence shows and the card waits.
    expect(readConnect(`${sentence}\n\n\`\`\`arca-connect\n{"app": "GOOG`, false)).toEqual({ markdown: sentence });
  });
});

function api(more: Partial<ConnectionsData> = {}): ConnectionsData {
  return {
    check: vi.fn(async (app: AppId) => verdict({ toolkit: app })),
    connect: vi.fn(async () => ({ url: "https://connect.composio.dev/link/test" })),
    disconnect: vi.fn(async () => ({ disconnected: true })),
    ...more,
  };
}
const shown = (node: React.ReactNode) => render(<LanguageProvider>{node}</LanguageProvider>);

describe("one card", () => {
  it("says what Arca reads before the sign-in, opens the app's own page, and shows nothing as connected yet", async () => {
    const openLink = vi.fn(async () => undefined);
    const data = api();
    shown(<ConnectionCard api={data} app="GOOGLECALENDAR" openLink={openLink} />);
    expect(await screen.findByText(en.promise.GOOGLECALENDAR)).toBeTruthy();
    expect(en.promise.GOOGLECALENDAR).toMatch(/only after you review and confirm it/);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Connect Google Calendar" })); });
    expect(data.connect).toHaveBeenCalledWith("GOOGLECALENDAR", expect.any(String));
    expect(openLink).toHaveBeenCalledWith("https://connect.composio.dev/link/test");
    expect(screen.getByRole("status").textContent).toBe(en.waiting);
    expect(screen.queryByText(en.connected)).toBeNull();
  });

  it("comes back by itself: a read every few seconds, and when the window regains focus, then names the account", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const check = vi.fn<ConnectionsData["check"]>(async () => verdict());
    const onConnected = vi.fn();
    const focusApp = vi.fn(async () => undefined);
    shown(<ConnectionCard api={api({ check })} app="GOOGLECALENDAR" openLink={async () => undefined} focusApp={focusApp} onConnected={onConnected} />);
    const open = await screen.findByRole("button", { name: "Connect Google Calendar" });
    await act(async () => { fireEvent.click(open); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    expect(screen.getByRole("status").textContent).toBe(en.waiting);
    expect(onConnected).not.toHaveBeenCalled();
    check.mockResolvedValue(verdict({ state: "connected", account: "owner@example.com", via: "google" }));
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect((await screen.findByRole("status")).textContent).toBe(en.connectedAs.replace("{account}", "owner@example.com"));
    expect(onConnected).toHaveBeenCalledTimes(1);
    expect(focusApp).toHaveBeenCalledTimes(1);
    const calls = check.mock.calls.length;
    await act(async () => { await vi.advanceTimersByTimeAsync(10_000); });
    expect(check.mock.calls.length).toBe(calls);
    expect(onConnected).toHaveBeenCalledTimes(1);
  });

  it("gives up when the page never finishes and says so", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    shown(<ConnectionCard api={api()} app="SLACK" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: "Connect Slack" });
    await act(async () => { fireEvent.click(open); });
    await act(async () => { await vi.advanceTimersByTimeAsync(WAIT_MS + 3500); });
    expect((await screen.findByRole("alert")).textContent).toBe(en.reason.closed);
    expect(screen.getByRole("button", { name: en.tryAgain })).toBeTruthy();
  });

  it.each([
    ["declined", { state: "failed", reason: "declined" } as const, en.reason.declined.replace("{app}", "Slack"), en.tryAgain],
    ["expired", { state: "attention", reason: "expired" } as const, en.reason.expired.replace("{app}", "Slack"), en.signInAgain],
    ["refused", { state: "attention", reason: "refused" } as const, en.reason.refused.replace("{app}", "Slack"), en.signInAgain],
    ["offline", { state: "failed", reason: "offline" } as const, en.reason.offline, en.tryAgain],
  ])("a %s sign-in has its own words and its own next step", async (_name, more, message, action) => {
    shown(<ConnectionCard api={api({ check: async () => verdict({ toolkit: "SLACK", ...more }) })} app="SLACK" openLink={async () => undefined} />);
    expect((await screen.findByRole("alert")).textContent).toBe(message);
    expect(screen.getByRole("button", { name: action })).toBeTruthy();
  });

  it("no network while the page is open keeps waiting instead of calling it a failure", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const check = vi.fn<ConnectionsData["check"]>(async () => verdict());
    shown(<ConnectionCard api={api({ check })} app="SLACK" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: "Connect Slack" });
    await act(async () => { fireEvent.click(open); });
    check.mockResolvedValue(verdict({ state: "failed", reason: "offline" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    expect(screen.getByRole("status").textContent).toBe(en.waiting);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("a read that throws is an offline failure with a way to check again", async () => {
    const check = vi.fn<ConnectionsData["check"]>().mockRejectedValueOnce(new Error("down")).mockResolvedValue(verdict({ state: "connected", account: "Studio team" }));
    shown(<ConnectionCard api={api({ check })} app="SLACK" openLink={async () => undefined} />);
    expect((await screen.findByRole("alert")).textContent).toBe(en.reason.offline);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: en.recheck })); });
    expect((await screen.findByRole("status")).textContent).toContain("Studio team");
  });

  it("a Mac with no Arca sign-in is told to sign in, with no button that cannot work", async () => {
    shown(<ConnectionCard api={api({ check: async () => verdict({ toolkit: "SLACK", canConnect: false, reason: "signedOut" }) })} app="SLACK" openLink={async () => undefined} />);
    expect((await screen.findByRole("alert")).textContent).toBe(en.reason.signedOut.replace("{app}", "Slack"));
    expect(screen.queryByRole("button", { name: /Connect Slack/ })).toBeNull();
  });

  it("a second Google account is named and not silently read", async () => {
    shown(<ConnectionCard api={api({ check: async () => verdict({ toolkit: "GMAIL", state: "connected", account: "owner@example.com", otherAccounts: 1 }) })} app="GMAIL" openLink={async () => undefined} />);
    await screen.findByText(en.connectedAs.replace("{account}", "owner@example.com"));
    expect(screen.getByText(en.others.replace("{count}", "1"))).toBeTruthy();
  });

  it("a connection that could not be started says why and keeps the button", async () => {
    const connect = vi.fn(async () => ({ reason: "offline" as const }));
    shown(<ConnectionCard api={api({ connect })} app="SLACK" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: "Connect Slack" });
    await act(async () => { fireEvent.click(open); });
    expect((await screen.findByRole("alert")).textContent).toBe(en.reason.offline);
    expect(screen.getByRole("button", { name: en.tryAgain })).toBeTruthy();
  });

  it("disconnect asks first, stops this Mac at once, and says when the link still stands at the provider", async () => {
    const disconnect = vi.fn<ConnectionsData["disconnect"]>().mockResolvedValue({ disconnected: true, atProvider: false });
    let connected = true;
    const check = vi.fn<ConnectionsData["check"]>(async () => connected ? verdict({ toolkit: "SLACK", state: "connected", account: "Studio team" }) : verdict({ toolkit: "SLACK" }));
    disconnect.mockImplementation(async () => { connected = false; return { disconnected: true, atProvider: false }; });
    shown(<ConnectionCard api={api({ check, disconnect })} app="SLACK" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: "Disconnect Slack" });
    await act(async () => { fireEvent.click(open); });
    expect(disconnect).not.toHaveBeenCalled();
    const ask = screen.getByRole("group", { name: "Disconnect Slack" });
    expect(within(ask).getByText(en.disconnectAsk.replace(/\{app\}/g, "Slack"))).toBeTruthy();
    await act(async () => { fireEvent.click(within(ask).getByRole("button", { name: "Disconnect Slack" })); });
    expect(disconnect).toHaveBeenCalledWith("SLACK");
    // Not connected at once, with the extra step spelled out, and the person can connect again.
    await waitFor(() => expect(screen.getByRole("button", { name: "Connect Slack" })).toBeTruthy());
    expect(screen.getByText(en.disconnectStayed.replace(/\{app\}/g, "Slack"))).toBeTruthy();
    expect(screen.queryByText(en.connectedAs.replace("{account}", "Studio team"))).toBeNull();
  });

  it("when the server removed the link too, there is nothing more to do; when nothing could be saved, the card says so", async () => {
    const disconnect = vi.fn<ConnectionsData["disconnect"]>().mockResolvedValueOnce({ disconnected: false, reason: "unavailable" }).mockResolvedValue({ disconnected: true, atProvider: true });
    shown(<ConnectionCard api={api({ check: async () => verdict({ toolkit: "GMAIL", state: "connected", account: "owner@example.com" }), disconnect })} app="GMAIL" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: "Disconnect Gmail" });
    await act(async () => { fireEvent.click(open); });
    await act(async () => { fireEvent.click(within(screen.getByRole("group", { name: "Disconnect Gmail" })).getByRole("button", { name: "Disconnect Gmail" })); });
    expect((await screen.findAllByRole("alert"))[0]!.textContent).toBe(en.disconnectFailed);
    await act(async () => { fireEvent.click(within(screen.getByRole("group", { name: "Disconnect Gmail" })).getByRole("button", { name: "Disconnect Gmail" })); });
    await waitFor(() => expect(screen.getByRole("button", { name: "Connect Gmail" })).toBeTruthy());
    expect(screen.queryByText(en.disconnectStayed.replace(/\{app\}/g, "Gmail"))).toBeNull();
  });

  it("this Mac's own calendar is offered when Google is not connected, and says so once it works", async () => {
    const allowMacCalendar = vi.fn(async () => undefined);
    const check = vi.fn<ConnectionsData["check"]>().mockResolvedValueOnce(verdict({ mac: "notDetermined" })).mockResolvedValue(verdict({ state: "connected", via: "mac", mac: "fullAccess" }));
    shown(<ConnectionCard api={api({ check, allowMacCalendar })} app="MACCALENDAR" openLink={async () => undefined} />);
    const open = await screen.findByRole("button", { name: en.useMac });
    await act(async () => { fireEvent.click(open); });
    expect(allowMacCalendar).toHaveBeenCalledTimes(1);
    expect((await screen.findByRole("status")).textContent).toBe(en.viaMac);
    expect(screen.queryByRole("button", { name: en.useMac })).toBeNull();
  });

  it("a denied Mac calendar points at System Settings instead of a button that does nothing", async () => {
    shown(<ConnectionCard api={api({ check: async () => verdict({ mac: "denied" }) })} app="MACCALENDAR" openLink={async () => undefined} />);
    expect(await screen.findByText(en.macOff)).toBeTruthy();
    expect(screen.queryByRole("button", { name: en.useMac })).toBeNull();
  });

  it("what a card promises is what the code does: Gmail names Auto Yes, Slack does not read messages, the calendar changes nothing", () => {
    expect(en.promise.GMAIL).toMatch(/only when you ask/);
    expect(en.promise.GMAIL).toMatch(/Auto Yes/);
    expect(en.promise.GMAIL).toMatch(/sends only what you approve/);
    expect(en.promise.SLACK).toMatch(/does not read your messages on its own/);
    expect(en.promise.SLACK).not.toMatch(/remember|decided/);
    expect(en.promise.GOOGLECALENDAR).toMatch(/only after you review and confirm it/);
    expect(words.ko.promise.GMAIL).toMatch(/Auto Yes/);
    expect(words.ko.promise.SLACK).toMatch(/메시지는 스스로 읽지 않아요/);
  });

  it("the sign-in page's wider permissions are named before the sign-in", async () => {
    shown(<ConnectionCard api={api()} app="GMAIL" openLink={async () => undefined} />);
    expect(await screen.findByText(en.wider)).toBeTruthy();
  });

  it("no Korean or English line asks the reader to pick a particle: no 을(를), 이(가), 을/를 and the like", () => {
    const lines: string[] = [];
    const walk = (value: unknown) => typeof value === "string" ? lines.push(value) : value && typeof value === "object" && Object.values(value).forEach(walk);
    walk(words);
    expect(lines.length).toBeGreaterThan(40);
    for (const line of lines) expect(line).not.toMatch(/[은는이가을를와과로으]\s*[(/]\s*[은는이가을를와과로으]|\(으\)|\(이\)|\(가\)|\(를\)/);
    // The message sent in the person's name, for every app, reads whole.
    for (const app of ["Gmail", "Google 캘린더", "Slack"]) expect(words.ko.resumeText.replace("{app}", app)).toBe(`${app} 연결을 마쳤어요. 아까 부탁한 것을 이어서 해 주세요.`);
    for (const why of Object.values(words.ko.reason)) expect(why.replace(/\{app\}/g, "Google 캘린더")).not.toMatch(/\{|\(/);
  });

  it("speaks Korean in 해요 style", async () => {
    localStorage.setItem("appLanguage", "ko");
    shown(<ConnectionCard api={api()} app="GMAIL" openLink={async () => undefined} />);
    expect(await screen.findByText(words.ko.promise.GMAIL)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Gmail 연결하기" })).toBeTruthy();
    for (const line of [...Object.values(words.ko.reason), ...Object.values(words.ko.promise), words.ko.waiting, words.ko.intro, words.ko.wider, words.ko.disconnectAsk, words.ko.disconnectStayed]) expect(line).toMatch(/(요|요\.|다)\.?$/);
  });

  it("the Connections page lists every app", async () => {
    shown(<ConnectionsPage api={api()} openLink={async () => undefined} />);
    for (const name of ["Gmail", "Google Calendar", "Slack"]) expect(await screen.findByRole("region", { name })).toBeTruthy();
  });
});

describe("the request goes on by itself", () => {
  it("sends the person's earlier request on once the app is connected, and never twice", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const check = vi.fn<ConnectionsData["check"]>(async () => verdict());
    const respond = vi.fn(async () => true);
    const data = fixtureData({ connections: api({ check }) });
    shown(<ChatConnect data={data} app="GOOGLECALENDAR" messageId="m1" latest respond={respond} />);
    const open = await screen.findByRole("button", { name: "Connect Google Calendar" });
    await act(async () => { fireEvent.click(open); });
    expect(respond).not.toHaveBeenCalled();
    check.mockResolvedValue(verdict({ state: "connected", account: "owner@example.com" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    await waitFor(() => expect(respond).toHaveBeenCalledTimes(1));
    expect(respond).toHaveBeenCalledWith(en.resumeText.replace("{app}", "Google Calendar"));
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(respond).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("button", { name: en.resume })).toBeNull();
  });

  it("offers one button when the message could not be sent, and not after it went on", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const check = vi.fn<ConnectionsData["check"]>(async () => verdict());
    const respond = vi.fn<(text: string) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValue(true);
    shown(<ChatConnect data={fixtureData({ connections: api({ check }) })} app="SLACK" messageId="m2" latest respond={respond} />);
    const open = await screen.findByRole("button", { name: "Connect Slack" });
    await act(async () => { fireEvent.click(open); });
    check.mockResolvedValue(verdict({ toolkit: "SLACK", state: "connected" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    const goOn = await screen.findByRole("button", { name: en.resume });
    await act(async () => { fireEvent.click(goOn); });
    expect(respond).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("button", { name: en.resume })).toBeNull();
  });

  it("an app that was already connected asks nothing", async () => {
    const respond = vi.fn(async () => true);
    shown(<ChatConnect data={fixtureData({ connections: api({ check: async app => verdict({ toolkit: app, state: "connected", account: app === "GOOGLECALENDAR" ? "owner@example.com" : undefined }) }) })} app="GOOGLECALENDAR" messageId="m3" latest respond={respond} />);
    await screen.findByText(en.connectedAs.replace("{account}", "owner@example.com"));
    expect(respond).not.toHaveBeenCalled();
  });
});

describe("in the main chat", () => {
  const MAIN = "a".repeat(64), OTHER = "c".repeat(64);
  const at = "2026-12-22T00:30:00Z";
  const reply = (id: string, markdown: string): ChatMessage => ({ id, role: "assistant", markdown, createdAt: at });
  const thread = (id: string, messages: ChatMessage[], more: Partial<ChatThread> = {}): ChatThread =>
    ({ id, title: id === MAIN ? "Arca" : "Plans", createdAt: at, updatedAt: at, provider: "codex", model: "gpt-6.2-sol", messages, ...more });
  const block = "I need your calendar for that.\n\n```arca-connect\n{\"app\": \"GOOGLECALENDAR\"}\n```";

  function open(threads: ChatThread[], connections: ConnectionsData | undefined) {
    startOnAgent();
    return render(<App data={fixtureData({ listChatThreads: async () => threads, readChatThread: async id => structuredClone(threads.find(row => row.id === id)!), ...(connections ? { connections } : {}) })} />);
  }

  it("shows the sentence with the calendar card under it, not the block, and the question goes on after connecting", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const check = vi.fn<ConnectionsData["check"]>(async () => verdict());
    const sent: string[] = [];
    startOnAgent();
    const threads = [thread(MAIN, [{ id: "q1", role: "user", markdown: "Show my calendar", createdAt: at }, { ...reply("r1", block), connectKey: "acace001-1234-5678-1234-123456789abc" }], { isMain: true })];
    render(<App data={fixtureData({
      listChatThreads: async () => threads, readChatThread: async id => structuredClone(threads.find(row => row.id === id)!),
      sendChatMessage: async (_id, text, onDelta) => { sent.push(text); onDelta("ok"); return reply("r2", "ok"); },
      connections: api({ check }),
    })} />);
    expect(await screen.findByText("I need your calendar for that.")).toBeTruthy();
    expect(document.body.textContent).not.toContain("arca-connect");
    const card = await screen.findByRole("region", { name: "Google Calendar" });
    await act(async () => { fireEvent.click(within(card).getByRole("button", { name: "Connect Google Calendar" })); });
    check.mockResolvedValue(verdict({ state: "connected", account: "owner@example.com" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    await waitFor(() => expect(sent.some(text => text.includes("Google Calendar") && text.includes("go on"))).toBe(true));
  });

  it("is only drawn in the main chat, and only where the host can connect apps", async () => {
    open([thread(MAIN, [reply("m1", "Morning.")], { isMain: true }), thread(OTHER, [reply("o1", block)])], api());
    await screen.findByText("Morning.");
    fireEvent.click(screen.getByRole("button", { name: "Plans" }));
    await screen.findByText(/I need your calendar/);
    expect(screen.queryByRole("region", { name: "Google Calendar" })).toBeNull();
    expect(document.body.textContent).toContain("arca-connect");
  });
});

describe("connection attempts", () => {
  it("one check in flight ignores a cancelled reply after retry", async () => {
    let release!: (v: Verdict) => void;
    const deferred = new Promise<Verdict>(resolve => { release = resolve; });
    const check = vi.fn<ConnectionsData["check"]>().mockResolvedValue(verdict());
    const cancel = vi.fn(async () => undefined);
    const onConnected = vi.fn();
    shown(<ConnectionCard api={api({ check, cancel })} app="SLACK" openLink={async () => undefined} onConnected={onConnected} />);
    const start = async () => {
      const button = await screen.findByRole("button", { name: "Connect Slack" });
      await act(async () => { fireEvent.click(button); });
    };
    await start();
    check.mockReturnValueOnce(deferred);
    await act(async () => { window.dispatchEvent(new Event("focus")); window.dispatchEvent(new Event("focus")); });
    expect(check).toHaveBeenCalledTimes(2);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: en.cancel })); });
    await start();
    expect(cancel).toHaveBeenCalledWith("SLACK", check.mock.calls[1]![1]);
    await act(async () => { release(verdict({ state: "connected" })); });
    expect(onConnected).not.toHaveBeenCalled();
    expect(screen.getByRole("status").textContent).toBe(en.waiting);
  });
  it("the total timeout preserves the last network failure", () => {
    const offline = step(waiting, { type: "verdict", verdict: verdict({ state: "failed", reason: "offline" }) });
    const pending = step(offline, { type: "verdict", verdict: verdict({ reason: "pending" }) });
    expect(step(pending, { type: "timeout" }).reason).toBe("offline");
  });
  it("rejects an untrusted sign-in address before opening it", async () => {
    const openLink = vi.fn(async () => undefined);
    shown(<ConnectionCard api={api({ connect: async () => ({ url: "https://connect.composio.dev.fake.invalid/link/x" }) })} app="GMAIL" openLink={openLink} />);
    fireEvent.click(await screen.findByRole("button", { name: "Connect Gmail" }));
    await screen.findByRole("alert");
    expect(openLink).not.toHaveBeenCalled();
  });
  it.each([true, false])("Mac permission resumes only the latest question, latest=%s", async latest => {
    const respond = vi.fn(async () => true);
    const data = fixtureData({ connections: api({
      check: async (app, client) => verdict({ toolkit: app, ...(client && app === "MACCALENDAR" ? { state: "connected", via: "mac" } : {}) }),
      allowMacCalendar: async () => undefined,
    }) });
    shown(<ChatConnect data={data} app="GOOGLECALENDAR" messageId={"mac-" + String(latest)} latest={latest} respond={respond} />);
    const button = await screen.findByRole("button", { name: en.useMac });
    await act(async () => { fireEvent.click(button); });
    await screen.findByText(en.viaMac);
    if (latest) expect(respond).toHaveBeenCalledWith(en.resumeText.replace("{app}", en.app.MACCALENDAR));
    else {
      expect(respond).not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: en.resume }).hasAttribute("disabled")).toBe(true);
    }
  });
  it("notifies the sharing parent on a successful first check without resuming chat", async () => {
    const onReady = vi.fn(), onConnected = vi.fn();
    shown(<ConnectionCard api={api({ check: async () => verdict({ state: "connected" }) })} app="GMAIL" openLink={async () => undefined} onReady={onReady} onConnected={onConnected} />);
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1));
    expect(onConnected).not.toHaveBeenCalled();
  });
});
