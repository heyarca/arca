import { readFileSync } from "node:fs";
import legacy from "../../../../fixtures/meeting-share/legacy.json";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { LocalMeeting, MeetingSharing, ShareState, SharedNotes } from "../data/localMeetings";
import { MeetingShareCard, SharePreferences } from "../screens/MeetingShare";
import { catalogs } from "../strings/catalog";
import { findSelectTrigger, pickOption, selectOptions, selectTrigger } from "./select";

const labels = catalogs.en;
const meeting: LocalMeeting = {
  id: "synthetic-meeting", createdAt: 0, phase: "complete", provider: null, model: null,
  segments: [], durationMs: 0, transcriptionMs: 0, notesMs: 0, error: null,
  notes: { title: "Juniper review", tldr: "Ship on Friday.", topics: [], decisions: ["We decided to ship."], promises: [] },
};
const fresh: ShareState = {
  shared: null, recipients: ["owner@example.com", "guest@example.com"], slackChannel: null,
  autoSend: true, gmail: true, slack: false,
};
function api(state: ShareState, approve: MeetingSharing["approve"] = vi.fn()): MeetingSharing {
  return {
    state: vi.fn().mockResolvedValue(state), approve,
    settings: vi.fn(), setSettings: vi.fn(),
    slack: vi.fn().mockResolvedValue({ connected: false, me: null, channels: [] }),
  };
}
const delivery = (to: string, fields: Partial<SharedNotes["emails"][number]> = {}) =>
  ({ to, startedAt: 1, sentAt: null, error: null, receipt: null, ...fields });

it("refreshes an untouched outgoing summary without overwriting a person's draft", async () => {
  const sharing = api(fresh);
  const view = render(<MeetingShareCard api={sharing} meeting={meeting} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  const update = (tldr: string) => view.rerender(<MeetingShareCard api={sharing} meeting={{ ...meeting, notes: { ...meeting.notes!, tldr } }} />);
  update("Updated summary.");
  expect(summary.value).toContain("Updated summary.");
  fireEvent.change(summary, { target: { value: "Personal outgoing draft" } });
  update("Another update.");
  expect(summary.value).toBe("Personal outgoing draft");
  expect(sharing.approve).not.toHaveBeenCalled();
});

it("sends nothing until the approval click, then sends the edited summary to the chosen recipients", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper review", summary: "Edited.", slack: null,
    emails: [delivery("owner@example.com", { sentAt: Date.UTC(2026, 11, 4, 9) })],
  });
  const sharing = api(fresh, approve);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  expect(summary.value).toContain("Ship on Friday.");
  expect(summary.value).toContain("- We decided to ship.");
  expect(screen.getByText(labels.meetingShareConnectSlack)).toBeTruthy();
  expect(approve).not.toHaveBeenCalled();
  fireEvent.change(summary, { target: { value: "Edited." } });
  fireEvent.click(screen.getByRole("button", { name: labels.meetingShareRemove.replace("{email}", "guest@example.com") }));
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareApprove })); });
  expect(approve).toHaveBeenCalledOnce();
  expect(approve).toHaveBeenCalledWith("synthetic-meeting", {
    subject: "Juniper review", summary: "Edited.", recipients: ["owner@example.com"], slackChannel: null, send: true,
  });
  expect(screen.getByRole("status").textContent).toMatch(/^Sent to 1 · /);
  expect(screen.queryByRole("button", { name: labels.meetingShareApprove })).toBeNull();
});

it("shows past deliveries instead of a second send, and retries only the failed recipient", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [delivery("owner@example.com", { sentAt: 5 }), delivery("bad@example.com", { sentAt: 6 })],
  });
  const sharing = api({ ...fresh, shared: {
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [delivery("owner@example.com", { sentAt: 5 }), delivery("bad@example.com", { error: "synthetic rejection" })],
  } }, approve);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  expect(await screen.findByText(labels.meetingShareFailed.replace("{reason}", "synthetic rejection"))).toBeTruthy();
  expect(screen.queryByLabelText(labels.meetingShareSummary)).toBeNull();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareRetry })); });
  expect(approve).toHaveBeenCalledWith("synthetic-meeting", expect.objectContaining({ recipients: ["bad@example.com"], send: true }));
  expect(screen.getByText(/^Sent to 2 · /)).toBeTruthy();
});

it("approves without sending when automatic send is off, and the settings save the rule", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [{ to: "owner@example.com", startedAt: null, sentAt: null, error: null, receipt: null }],
  });
  const sharing = api({ ...fresh, autoSend: false }, approve);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  const approveOnly = await screen.findByRole("button", { name: labels.meetingShareApproveOnly });
  await act(async () => { fireEvent.click(approveOnly); });
  expect(approve.mock.calls[0]?.[1].send).toBe(false);
  expect(screen.getByText(labels.meetingShareApproved)).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.meetingShareSendNow })).toBeTruthy();

  const settings = { autoSend: true, recipients: "attendees" as const, slackChannel: null };
  const prefs = api(fresh);
  prefs.settings = vi.fn().mockResolvedValue(settings);
  prefs.setSettings = vi.fn().mockImplementation(async (next) => next);
  render(<SharePreferences api={prefs} />);
  const toggle = await screen.findByRole<HTMLInputElement>("switch", { name: labels.meetingShareAuto });
  expect(toggle.checked).toBe(true);
  pickOption(labels.meetingShareDefault, labels.meetingShareJustMe);
  await vi.waitFor(() => expect(prefs.setSettings).toHaveBeenCalledWith({ ...settings, recipients: "me" }));
});

it("marks an unconfirmed send as needing a check and sends it again only after an explicit confirm", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [delivery("owner@example.com", { sentAt: 5 }), delivery("lost@example.com", { error: "unknown" }),
      delivery("bad@example.com", { sentAt: 7 })],
  });
  const sharing = api({ ...fresh, shared: {
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [delivery("owner@example.com", { sentAt: 5 }), delivery("lost@example.com", { error: "unknown" }),
      delivery("bad@example.com", { error: "GMAIL refused the message (HTTP 200)" })],
  } }, approve);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  expect(await screen.findByText("Needs checking")).toBeTruthy();
  expect(screen.getByText(labels.meetingShareUnconfirmed)).toBeTruthy();
  // "Retry the unsent ones" covers only the recipient that definitely failed.
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareRetry })); });
  expect(approve).toHaveBeenLastCalledWith("synthetic-meeting", {
    subject: "Juniper review", summary: "x", recipients: ["bad@example.com"], slackChannel: null, send: true,
  });
  // The unknown one needs its own button and a second, explicit confirm.
  fireEvent.click(screen.getByRole("button", { name: "Send again (may duplicate)" }));
  expect(approve).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("alert").textContent).toMatch(/duplicate/);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send again anyway" })); });
  expect(approve).toHaveBeenLastCalledWith("synthetic-meeting", expect.objectContaining({
    recipients: ["lost@example.com"], send: true, resendUnknown: true,
  }));
});

it("after a failed send, shows what the daemon recorded instead of the compose form", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockRejectedValue(new Error("connection reset"));
  const sharing = api(fresh, approve);
  sharing.state = vi.fn<MeetingSharing["state"]>()
    .mockResolvedValueOnce(fresh)
    .mockResolvedValueOnce({ ...fresh, shared: {
      approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
      emails: [delivery("owner@example.com", { sentAt: 5 }), delivery("guest@example.com", { error: "unknown" })],
    } });
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  const send = await screen.findByRole("button", { name: labels.meetingShareApprove });
  await act(async () => { fireEvent.click(send); });
  expect(sharing.state).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("alert").textContent).toBe(labels.meetingShareError);
  expect(screen.getByText(/^Sent to 1 · /)).toBeTruthy();
  expect(screen.getByText("Needs checking")).toBeTruthy();
  expect(screen.queryByLabelText(labels.meetingShareSummary)).toBeNull();
});

it("offers attendees of an uncertain calendar match as unselected suggestions", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper review", summary: "x", slack: null, emails: [],
  });
  const state = { ...fresh, recipients: ["owner@example.com"], suggestion: { title: "Juniper sync", emails: ["guest@example.com"] } };
  render(<MeetingShareCard api={api(state, approve)} meeting={meeting} />);
  expect(await screen.findByText("Invited to Juniper sync on your calendar")).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.meetingShareRemove.replace("{email}", "guest@example.com") })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Add guest@example.com" }));
  expect(screen.queryByText("Invited to Juniper sync on your calendar")).toBeNull();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareApprove })); });
  expect(approve).toHaveBeenCalledWith("synthetic-meeting", expect.objectContaining({
    recipients: ["owner@example.com", "guest@example.com"],
  }));
});

it("shows a send claimed by another device and offers no second send", async () => {
  const sharing = api({ ...fresh, elsewhere: { sharedAt: "2026-12-04T01:02:03Z", sharedTo: "owner@example.com" } } as ShareState);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  expect(await screen.findByText("Already sent from another device.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.meetingShareApprove })).toBeNull();
});

it("connects Gmail from an unconnected card: the daemon starts it, the browser opens its page, and coming back reads the card again", async () => {
  const sharing = api({ ...fresh, gmail: false, slack: false, recipients: [] });
  const connect = vi.fn().mockResolvedValue({ url: "https://connect.example/gmail" });
  sharing.connect = connect;
  const openLink = vi.fn().mockResolvedValue(undefined);
  render(<MeetingShareCard api={sharing} meeting={meeting} openLink={openLink} />);
  expect(await screen.findByText(labels.meetingShareConnect)).toBeTruthy();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Connect Gmail" })); });
  expect(connect).toHaveBeenCalledWith("GMAIL");
  expect(openLink).toHaveBeenCalledWith("https://connect.example/gmail");
  expect(screen.getByText("Finish connecting in your browser, then come back here.")).toBeTruthy();
  expect(sharing.state).toHaveBeenCalledTimes(1);
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(sharing.state).toHaveBeenCalledTimes(2);
});

it("shows an inline error with Retry when connecting could not start, and never opens Settings", async () => {
  const opened = vi.fn();
  window.addEventListener("arca:provider-settings", opened);
  const sharing = api({ ...fresh, gmail: false, slack: false, recipients: [] });
  sharing.connect = vi.fn().mockRejectedValueOnce(new Error("no")).mockResolvedValue({ url: "https://connect.example/slack" });
  const openLink = vi.fn().mockResolvedValue(undefined);
  render(<MeetingShareCard api={sharing} meeting={meeting} openLink={openLink} />);
  const slackButton = await screen.findByRole("button", { name: "Connect Slack" });
  await act(async () => { fireEvent.click(slackButton); });
  expect(screen.getByRole("alert").textContent).toContain("Couldn't start connecting");
  expect(screen.queryByText("Finish connecting in your browser, then come back here.")).toBeNull();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Retry" })); });
  expect(sharing.connect).toHaveBeenCalledTimes(2);
  expect(openLink).toHaveBeenCalledWith("https://connect.example/slack");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(opened).not.toHaveBeenCalled();
  window.removeEventListener("arca:provider-settings", opened);
});

it("keeps waiting after connecting Gmail until Gmail itself is connected, even if Slack already is", async () => {
  const sharing = api({ ...fresh, gmail: false, slack: true });
  sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/gmail" });
  render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
  const connectButton = await screen.findByRole("button", { name: "Connect" });
  await act(async () => { fireEvent.click(connectButton); });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  // Slack was already connected; the card still reads again on each focus until Gmail shows up.
  expect(sharing.state).toHaveBeenCalledTimes(3);
});

it("keeps a recipient the person removed when the card is read again after connecting Slack, and adds only what is new", async () => {
  const state = { ...fresh, gmail: true, slack: false };
  const sharing = api(state);
  sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/slack" });
  sharing.state = vi.fn<MeetingSharing["state"]>()
    .mockResolvedValueOnce(state)
    .mockResolvedValue({ ...state, slack: true, slackChannel: "U0SELF", recipients: [...state.recipients, "new@example.com"] });
  sharing.slack = vi.fn().mockResolvedValue({ connected: true, me: "U0SELF", channels: [] });
  render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
  const remove = await screen.findByRole("button", { name: labels.meetingShareRemove.replace("{email}", "guest@example.com") });
  fireEvent.click(remove);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Connect" })); });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(sharing.state).toHaveBeenCalledTimes(2);
  expect(screen.queryByText("guest@example.com")).toBeNull();
  expect(screen.getByText("owner@example.com")).toBeTruthy();
  expect(screen.getByText("new@example.com")).toBeTruthy();
});

it("shows the inline error, not Settings, when the shell cannot start a connection itself", async () => {
  const opened = vi.fn();
  window.addEventListener("arca:provider-settings", opened);
  render(<MeetingShareCard api={api({ ...fresh, gmail: false, slack: false, recipients: [] })} meeting={meeting} />);
  fireEvent.click(await screen.findByRole("button", { name: "Connect Gmail" }));
  expect((await screen.findByRole("alert")).textContent).toContain("Couldn't start connecting");
  expect(opened).not.toHaveBeenCalled();
  window.removeEventListener("arca:provider-settings", opened);
});

it("reads the card again on its own while connecting, so a link that turns active a moment later shows up without refocusing", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const sharing = api({ ...fresh, gmail: false, slack: false, recipients: [] });
    sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/gmail" });
    sharing.state = vi.fn<MeetingSharing["state"]>()
      .mockResolvedValueOnce({ ...fresh, gmail: false, slack: false, recipients: [] })
      .mockResolvedValueOnce({ ...fresh, gmail: false, slack: false, recipients: [] })
      .mockResolvedValue({ ...fresh, gmail: true, slack: false });
    render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
    const connectGmail = await screen.findByRole("button", { name: "Connect Gmail" });
    await act(async () => { fireEvent.click(connectGmail); });
    expect(screen.getByRole("status").textContent).toContain("Finish connecting");
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    expect(sharing.state).toHaveBeenCalledTimes(3);
    expect(screen.queryByText("Finish connecting in your browser, then come back here.")).toBeNull();
  } finally { vi.useRealTimers(); }
});

it("asks a signed-out Mac user to sign in instead of offering Connect buttons that cannot work", async () => {
  render(<MeetingShareCard api={api({ ...fresh, gmail: false, slack: false, recipients: [], canConnect: false } as never)} meeting={meeting} />);
  expect(await screen.findByText("Sign in to Arca to connect Gmail or Slack here.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Connect Gmail" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Connect Slack" })).toBeNull();
});

it.each(["gmail", "slack"])("offers no Connect for the other app to a signed-out Mac user with only %s linked", async (active) => {
  render(<MeetingShareCard api={api({ ...fresh, canConnect: false, gmail: active === "gmail", slack: active === "slack" } as never)} meeting={meeting} openLink={vi.fn()} />);
  await screen.findByRole("heading", { name: labels.meetingShareTitle });
  expect(screen.queryByRole("button", { name: "Connect" })).toBeNull();
});

it("drops an older read that lands after a newer one, so a finished connection is not undone", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const off = { ...fresh, gmail: false, slack: false, recipients: [] };
    let old!: (s: ShareState) => void;
    const sharing = api(off);
    sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/gmail" });
    sharing.state = vi.fn<MeetingSharing["state"]>().mockResolvedValueOnce(off)
      .mockReturnValueOnce(new Promise((resolve) => { old = resolve; })).mockResolvedValue(fresh);
    render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
    const button = await screen.findByRole("button", { name: "Connect Gmail" });
    await act(async () => { fireEvent.click(button); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(screen.getByLabelText(labels.meetingShareSummary)).toBeTruthy();
    await act(async () => { old(off); });
    expect(screen.queryByRole("button", { name: "Connect Gmail" })).toBeNull();
    expect(screen.getByLabelText(labels.meetingShareSummary)).toBeTruthy();
  } finally { vi.useRealTimers(); }
});

it("shows the connection when each read takes longer than the 3-second poll", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const off = { ...fresh, gmail: false, slack: false, recipients: [] };
    const sharing = api(off);
    sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/gmail" });
    sharing.state = vi.fn<MeetingSharing["state"]>().mockResolvedValueOnce(off)
      .mockImplementation(() => new Promise((resolve) => setTimeout(() => resolve(fresh), 4000)));
    render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
    const button = await screen.findByRole("button", { name: "Connect Gmail" });
    await act(async () => { fireEvent.click(button); });
    for (let i = 0; i < 4; i++) await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(screen.queryByRole("button", { name: "Connect Gmail" })).toBeNull();
  } finally { vi.useRealTimers(); }
});

it("keeps the sent receipt when a read started before the approval lands after it", async () => {
  const sharing = api(fresh, vi.fn<MeetingSharing["approve"]>().mockResolvedValue({
    approvedAt: 1, subject: "Juniper", summary: "Sent", slack: null, emails: [delivery("owner@example.com", { sentAt: 2 })],
  }));
  sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/slack" });
  let finish!: (s: ShareState) => void;
  sharing.state = vi.fn<MeetingSharing["state"]>().mockResolvedValueOnce(fresh)
    .mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
  const connect = await screen.findByRole("button", { name: "Connect" });
  await act(async () => { fireEvent.click(connect); });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareApprove })); });
  expect(screen.getByText(/^Sent to 1/)).toBeTruthy();
  await act(async () => { finish({ ...fresh, slack: true }); });
  expect(screen.getByText(/^Sent to 1/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.meetingShareApprove })).toBeNull();
});

it("loads Slack channels once Slack shows up, even if the next read fails", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const off = { ...fresh, gmail: false, slack: false, recipients: [] };
    const sharing = api(off);
    sharing.connect = vi.fn().mockResolvedValue({ url: "https://connect.example/slack" });
    sharing.slack = vi.fn().mockResolvedValue({ connected: true, me: "SELF", channels: [] });
    sharing.state = vi.fn<MeetingSharing["state"]>().mockResolvedValueOnce(off)
      .mockResolvedValueOnce({ ...off, slack: true, slackChannel: "SELF" })
      .mockRejectedValue(new Error("offline"));
    render(<MeetingShareCard api={sharing} meeting={meeting} openLink={vi.fn().mockResolvedValue(undefined)} />);
    const connect = await screen.findByRole("button", { name: "Connect Slack" });
    await act(async () => { fireEvent.click(connect); });
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    expect(sharing.slack).toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});

it("picks the default Slack channel and can clear it again", async () => {
  const settings = { autoSend: false, recipients: "attendees" as const, slackChannel: "C-gone" };
  const prefs = api(fresh);
  prefs.settings = vi.fn().mockResolvedValue(settings);
  prefs.setSettings = vi.fn().mockImplementation(async (next) => next);
  prefs.slack = vi.fn().mockResolvedValue({ connected: true, me: "U-self", channels: [{ id: "C-team", name: "team" }] });
  render(<SharePreferences api={prefs} />);
  const slack = await findSelectTrigger(labels.meetingShareSlackDefault);
  // A saved channel the workspace no longer lists stays visible as itself.
  expect(slack.textContent).toBe("C-gone");
  expect(selectOptions(labels.meetingShareSlackDefault)).toEqual([labels.meetingShareSlackNone, labels.meetingShareSlackMe, "#team", "C-gone"]);
  pickOption(labels.meetingShareSlackDefault, "#team");
  await vi.waitFor(() => expect(prefs.setSettings).toHaveBeenLastCalledWith({ ...settings, slackChannel: "C-team" }));
  await vi.waitFor(() => expect(selectTrigger(labels.meetingShareSlackDefault).textContent).toBe("#team"));
  pickOption(labels.meetingShareSlackDefault, labels.meetingShareSlackNone);
  await vi.waitFor(() => expect(prefs.setSettings).toHaveBeenLastCalledWith({ ...settings, slackChannel: null }));
  await vi.waitFor(() => expect(selectTrigger(labels.meetingShareSlackDefault).textContent).toBe(labels.meetingShareSlackNone));
});

const promise = (who: string, what: string, due: string | null) =>
  ({ who, what, beneficiary: null, due, dueSegment: null, segment: 0, receipt: null });
const withNotes = (notes: Record<string, unknown>) => notes as unknown as NonNullable<LocalMeeting["notes"]>;
const sendButton = () => screen.getByRole<HTMLButtonElement>("button", { name: labels.meetingShareApprove });
const pdf = { make: () => Promise.resolve({ base64: btoa("%PDF-1.4 test"), pages: 1, bytes: 13 }) };

it("the card shows the one text the daemon built, so it and the popup send the same words", async () => {
  const text = "One sentence.\n\n## Promises\n- Mina · Send report · 2026-12-04 15:00\n\n## Pricing\n- Keep the free plan";
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api({ ...fresh, text } as ShareState, approve)} meeting={meeting} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  expect(summary.value).toBe(text);
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve).toHaveBeenCalledWith(meeting.id, expect.objectContaining({ summary: text }));
});

const sentNotes = { approvedAt: 1, subject: "Juniper review", summary: "x", slack: null, emails: [delivery("owner@example.com", { sentAt: 5 })] };

it("falls back to the whole notes, uncut, when the daemon sent no text, and the person can edit before sending", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const notes = withNotes({
    title: "Review", tldr: "One sentence.", decisions: [], promises: [promise("Mina", "Send report", "2026-12-04 15:00")],
    topics: [{ title: "Pricing", body: "- Keep the free plan" }, { title: "Hiring", body: "  Two roles open.  " }],
  });
  render(<MeetingShareCard api={api({ ...fresh, text: null } as ShareState, approve)} meeting={{ ...meeting, notes } as LocalMeeting} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  expect(summary.value).toBe(
    "One sentence.\n\n## Promises\n- Mina · Send report · 2026-12-04 15:00\n\n## Pricing\n- Keep the free plan\n\n## Hiring\nTwo roles open.");
  fireEvent.change(summary, { target: { value: "Edited by hand" } });
  await act(async () => { fireEvent.click(await screen.findByRole("button", { name: labels.meetingShareApprove })); });
  expect(approve).toHaveBeenCalledWith(meeting.id, expect.objectContaining({ summary: "Edited by hand" }));
});

beforeEach(() => { URL.createObjectURL = vi.fn(() => "blob:arca/pdf"); URL.revokeObjectURL = vi.fn(); });

it("once the text is edited the PDF of the original notes is unticked and says so, and can be ticked again", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api({ ...fresh, text: "Original text." } as ShareState, approve)} meeting={meeting} pdf={pdf} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  const attach = await screen.findByRole<HTMLInputElement>("checkbox", { name: /original notes/i });
  expect(attach.checked).toBe(true);
  fireEvent.change(summary, { target: { value: "Edited text." } });
  expect(attach.checked).toBe(false);
  expect(screen.getByText(/not attached/i)).toBeTruthy();
  // Ticked again on purpose, then sent: the PDF goes.
  fireEvent.click(attach);
  expect(attach.checked).toBe(true);
  await vi.waitFor(() => expect(sendButton().disabled).toBe(false));
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1].attachment).toMatchObject({ name: expect.stringContaining(".pdf") });
});

it("sends the edited text without the PDF of the original notes", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api({ ...fresh, text: "Original text." } as ShareState, approve)} meeting={meeting} pdf={pdf} />);
  const summary = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  await screen.findByRole("checkbox", { name: /original notes/i });
  fireEvent.change(summary, { target: { value: "Edited text." } });
  await vi.waitFor(() => expect(sendButton().disabled).toBe(false));
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1]).toMatchObject({ summary: "Edited text." });
  expect(approve.mock.calls[0]?.[1].attachment).toBeUndefined();
});

const failedRecord = {
  ...sentNotes, summary: "Edited, no private pricing.", withAttachment: false,
  accounts: ["gmail-A", null] as [string, null], emails: [delivery("owner@example.com", { error: "refused" })],
};

it("keeps a reopened text-only send text-only after PDF generation", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api({ ...fresh, shared: failedRecord }, approve)} meeting={meeting} pdf={pdf} />);
  const retry = await screen.findByRole("button", { name: labels.meetingShareRetry });
  await act(async () => { fireEvent.click(retry); });
  expect(approve.mock.calls[0]?.[1].attachment).toBeUndefined();
  expect(screen.getByText("No PDF attached")).toBeTruthy();
});

it("requires a fresh choice before retrying a previously attached PDF", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const shared = { ...failedRecord, withAttachment: true, attachment: { name: "old.pdf", bytes: 13, notesVersion: "v1" } };
  render(<MeetingShareCard api={api({ ...fresh, shared }, approve)} meeting={meeting} pdf={pdf} />);
  const retry = await screen.findByRole("button", { name: labels.meetingShareRetry });
  expect(screen.getByText(/old.pdf/)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>("checkbox", { name: /original notes/i }).checked).toBe(false);
  await act(async () => { fireEvent.click(retry); });
  expect(approve.mock.calls[0]?.[1].attachment).toBeUndefined();
});

it("warns about topics present only in the PDF before approval", async () => {
  const state = { ...fresh, text: "Shortened", leftOut: 2 };
  render(<MeetingShareCard api={api(state)} meeting={meeting} pdf={pdf} />);
  await screen.findByLabelText(labels.meetingShareSummary);
  expect(screen.getByText(/PDF includes 2 topics omitted/i)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>("checkbox").checked).toBe(false);
});

it("passes the displayed connections and notes version with the approval", async () => {
  const state = { ...fresh, accounts: ["gmail-A", null] as [string, null], notesVersion: "v1" };
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api(state, approve)} meeting={meeting} />);
  await screen.findByLabelText(labels.meetingShareSummary);
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1]).toMatchObject({ accounts: state.accounts, notesVersion: "v1" });
});

it("blocks retry when the connection changed after approval", async () => {
  const state = { ...fresh, accounts: ["gmail-B", null] as [string, null], shared: failedRecord };
  render(<MeetingShareCard api={api(state)} meeting={meeting} />);
  await screen.findByText(/refused/);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.meetingShareRetry }).disabled).toBe(true);
  expect(screen.getByRole("alert").textContent).toMatch(/account/i);
});

it.each(["loading", "failed", "unnamed"])("excludes the saved Slack channel while %s", async (status) => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const sharing = api({ ...fresh, slack: true, slackChannel: "C0TEAM" }, approve);
  sharing.slack = status === "loading" ? () => new Promise(() => {}) : status === "failed" ? async () => { throw Error(); }
    : async () => ({ connected: true, me: null, channels: [{ id: "C0TEAM", name: "" }] });
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  await screen.findByLabelText(labels.meetingShareSummary);
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1].slackChannel).toBeNull();
});

it("does not add a different mailbox to a rejected approval or reselect an unchecked PDF", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockRejectedValue(Error("changed"));
  const first = { ...fresh, accounts: ["gmail-A", null] as [string, null] };
  const sharing = api(first, approve);
  sharing.state = vi.fn().mockResolvedValueOnce(first).mockResolvedValue({ ...first, accounts: ["gmail-B", null], recipients: ["other@example.com"] });
  render(<MeetingShareCard api={sharing} meeting={meeting} pdf={pdf} />);
  const attach = await screen.findByRole<HTMLInputElement>("checkbox");
  fireEvent.click(attach);
  await vi.waitFor(() => expect(sendButton().disabled).toBe(false));
  await act(async () => { fireEvent.click(sendButton()); });
  expect(screen.queryByText("other@example.com")).toBeNull();
  expect(attach.checked).toBe(false);
  expect(sendButton().disabled).toBe(true);
  expect(screen.getByText(/connected account changed/i)).toBeTruthy();
});

it("shows the saved message above retry and the PDF version change before reattaching", async () => {
  const shared = { ...failedRecord, withAttachment: true, attachment: { name: "old.pdf", bytes: 13, notesVersion: "v1" } };
  render(<MeetingShareCard api={api({ ...fresh, shared, notesVersion: "v2" })} meeting={meeting} pdf={{ ...pdf, notesVersion: "v2" }} />);
  await screen.findByRole("button", { name: labels.meetingShareRetry });
  expect(screen.getByText(failedRecord.summary)).toBeTruthy();
  expect(screen.getByText(/PDF is from a different version/i)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>("checkbox").checked).toBe(false);
});

it("reports mixed PDF choices per recipient without claiming the whole send had no PDF", async () => {
  const shared = { ...failedRecord, emails: [
    delivery("first@example.com", { sentAt: 5, attachment: { name: "original.pdf", bytes: 10, notesVersion: "v1" } }),
    delivery("second@example.com", { sentAt: 6, attachment: null }),
  ] };
  render(<MeetingShareCard api={api({ ...fresh, shared })} meeting={meeting} />);
  expect(await screen.findByText("original.pdf")).toBeTruthy();
  expect(screen.getAllByText("No PDF attached")).toHaveLength(1);
  expect(screen.getByText("No PDF attached").closest("li")?.textContent).toContain("second@example.com");
});

it("does not describe a legacy PDF approval with missing file metadata as text only", async () => {
  const shared = { ...failedRecord, withAttachment: true };
  render(<MeetingShareCard api={api({ ...fresh, shared })} meeting={meeting} />);
  await screen.findByRole("button", { name: labels.meetingShareRetry });
  expect(screen.queryByText("No PDF attached")).toBeNull();
  expect(screen.getByText(/PDF was selected/i)).toBeTruthy();
});

const prior = { ...fresh, notesVersion: "v1", accounts: ["gmail-current", null] as [string, null],
  gmailAddress: "current@example.org", shared: legacy.shared };

it("requires explicit approval for earlier records and excludes delivered addresses", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  render(<MeetingShareCard api={api(prior, approve)} meeting={meeting} />);
  const retry = await screen.findByRole<HTMLButtonElement>("button", { name: labels.meetingShareRetry });
  expect(screen.queryByText(/account changed/i)).toBeNull();
  expect(screen.getByText(/current@example.org/)).toBeTruthy();
  expect(retry.disabled).toBe(true);
  fireEvent.click(screen.getByRole("checkbox", { name: /approve/i }));
  expect(approve).not.toHaveBeenCalled();
  await act(async () => { fireEvent.click(retry); });
  expect(approve).toHaveBeenCalledWith(meeting.id, expect.objectContaining({
    recipients: ["retry@example.org", "waiting@example.org"], accounts: prior.accounts,
    reapproveLegacy: true, summary: prior.shared.summary,
  }));
});

it("does not infer a missing PDF from the legacy delivery fields", async () => {
  const shared = { ...legacy.shared, withAttachment: false, emails: [{ ...legacy.shared.emails[0]!, attachment: null }] };
  render(<MeetingShareCard api={api({ ...prior, shared })} meeting={meeting} />);
  await screen.findByText("sent@example.org");
  expect(screen.queryByText("No PDF attached")).toBeNull();
  expect(screen.getByText(/old-plan.pdf/)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("keeps an unverified legacy DM out of the default picker and the request", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const sharing = api({ ...fresh, slack: true, slackChannel: legacy.settings.slackChannel }, approve);
  sharing.settings = vi.fn().mockResolvedValue(legacy.settings);
  sharing.slack = vi.fn().mockResolvedValue({ connected: true, me: null, channels: [] });
  render(<><SharePreferences api={sharing} /><MeetingShareCard api={sharing} meeting={meeting} /></>);
  await screen.findByLabelText(labels.meetingShareSummary);
  expect(screen.queryByText(legacy.settings.slackChannel)).toBeNull();
  expect(sharing.setSettings).not.toHaveBeenCalled();
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1].slackChannel).toBeNull();
});

it("refreshes an old meeting's corrected due date in place before approval", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const old = { ...meeting, notes: { ...meeting.notes!, ...legacy.notes } };
  const sharing = api(fresh, approve);
  const text = (due: string) => "## Promises\n- Mina · Review plan · " + due;
  sharing.state = vi.fn().mockResolvedValueOnce({ ...fresh, notesVersion: "v1", text: text("2027-01-02") })
    .mockResolvedValue({ ...fresh, notesVersion: "v2", text: text("2027-01-09") });
  const view = render(<MeetingShareCard api={sharing} meeting={old} pdf={{ ...pdf, notesVersion: "v1" }} />);
  const body = await screen.findByLabelText<HTMLTextAreaElement>(labels.meetingShareSummary);
  expect(body.value).toBe(text("2027-01-02"));
  const next = { ...old, notes: { ...old.notes, promises: old.notes.promises.map((p) => ({ ...p, due: "2027-01-09" })) } };
  view.rerender(<MeetingShareCard api={sharing} meeting={next} pdf={{ ...pdf, notesVersion: "v2" }} />);
  expect(sendButton().disabled).toBe(true);
  await vi.waitFor(() => expect(body.value).toBe(text("2027-01-09")));
  expect(screen.getByRole("alert").textContent).toMatch(/notes changed/i);
  await vi.waitFor(() => expect(sendButton().disabled).toBe(false));
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1]).toMatchObject({ summary: text("2027-01-09"), notesVersion: "v2" });
});

it("keeps the older email PDF unknown after only the legacy Slack post was retried", async () => {
  const shared = { ...legacy.shared, accounts: ["gmail-current", "slack-current"] as [string, string],
    attachment: undefined, withAttachment: false, emails: [legacy.shared.emails[0]!],
    slack: delivery("C0TEAM", { sentAt: 50 }) };
  render(<MeetingShareCard api={api({ ...prior, accounts: shared.accounts, shared })} meeting={meeting} />);
  await screen.findByText("sent@example.org");
  expect(screen.queryByText("No PDF attached")).toBeNull();
});

it("leaves long approved messages in the meeting document's scroll area", () => {
  const style = readFileSync("src/styles/meeting-share.css", "utf8");
  const rule = style.match(/\.meeting-share-message p\s*\{([^}]*)\}/)?.[1];
  expect(rule).toContain("pre-wrap");
  expect(rule).not.toMatch(/max-height|overflow(?:-y)?:\s*(auto|scroll)/);
});

it.each([
  [undefined, undefined, null], ["", "", null], ["slack", "other", null], ["slack", "slack", "C0TEAM"],
] as const)("checks both Slack account IDs (%s, %s) before including the channel", async (account, target, expected) => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sentNotes);
  const sharing = api({ ...fresh, slack: true, slackChannel: "C0TEAM", accounts: account === undefined ? undefined : ["gmail", account] }, approve);
  const result = { connected: true, account: target, me: null, channels: [{ id: "C0TEAM", name: "team" }] };
  let finish!: (value: typeof result) => void;
  const lookup = new Promise<typeof result>((resolve) => { finish = resolve; });
  sharing.slack = vi.fn().mockReturnValue(lookup);
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  await screen.findByLabelText(labels.meetingShareSummary);
  await vi.waitFor(() => expect(sharing.slack).toHaveBeenCalled());
  await act(async () => { finish(result); });
  if (expected) expect(selectTrigger(labels.meetingShareSlack).textContent).toBe("#team");
  else expect(screen.queryByText("#team")).toBeNull();
  await act(async () => { fireEvent.click(sendButton()); });
  expect(approve.mock.calls[0]?.[1].slackChannel).toBe(expected);
});

it("keeps the previous PDF separate from a text-only retry", async () => {
  const shared = { ...failedRecord, legacyAttachment: legacy.shared.attachment,
    emails: [legacy.shared.emails[0]!, delivery("retry@example.org", { sentAt: 6, attachment: null })] };
  render(<MeetingShareCard api={api({ ...fresh, shared })} meeting={meeting} />);
  await screen.findByText(/sent@example.org/);
  expect(screen.getByText(/PDF on record · old-plan.pdf/)).toBeTruthy();
  expect(screen.getByText("No PDF attached").closest("li")?.textContent).toContain("retry@example.org");
});

it.each(["Juniper", null])("names the available accounts for a legacy approval (workspace %s)", async (slackTeam) => {
  const state = { ...prior, accounts: ["gmail-id", "slack-id"] as [string, string], gmailAddress: null,
    slack: true, slackTeam, shared: { ...legacy.shared, slack: delivery("C0TEAM", { error: "refused" }) } };
  const sharing = api(state);
  sharing.slack = vi.fn().mockResolvedValue({ connected: true, account: "slack-id", me: null, channels: [{ id: "C0TEAM", name: "team" }] });
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  await screen.findByRole("checkbox", { name: /approve/i });
  expect(screen.queryByText(/gmail-id|slack-id/)).toBeNull();
  expect(screen.getByText(/connected Gmail account/i)).toBeTruthy();
  expect(screen.getByText(new RegExp(slackTeam ?? "connected Slack account", "i"))).toBeTruthy();
});

it.each(["gmailAddress", "slackTeam"])("blocks legacy approval until a missing %s is reloaded", async (field) => {
  const identified = { ...prior, accounts: ["gmail-id", "slack-id"] as [string, string],
    slack: true, slackTeam: "Juniper", shared: { ...legacy.shared, slack: delivery("C0TEAM", { error: "refused" }) } };
  const sharing = api(identified);
  sharing.state = vi.fn().mockResolvedValueOnce({ ...identified, [field]: " " }).mockResolvedValue(identified);
  sharing.slack = vi.fn().mockResolvedValue({ connected: true, account: "slack-id", channels: [{ id: "C0TEAM", name: "team" }] });
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  const checkbox = await screen.findByRole<HTMLInputElement>("checkbox", { name: /approve/i });
  expect(checkbox.disabled).toBe(true);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.meetingShareRetry }).disabled).toBe(true);
  expect(screen.getByText(/verify the sending account/i).getAttribute("role")).toBe("alert");
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: /reload/i })); });
  expect(checkbox.disabled).toBe(false);
  expect(checkbox.checked).toBe(false);
  expect(sharing.approve).not.toHaveBeenCalled();
});

it("quietly refreshes the version saved here but warns about the next outside edit", async () => {
  const sharing = api(fresh);
  sharing.state = vi.fn().mockResolvedValueOnce({ ...fresh, notesVersion: "v1", text: "old" })
    .mockResolvedValueOnce({ ...fresh, notesVersion: "v2", text: "mine" })
    .mockResolvedValue({ ...fresh, notesVersion: "v3", text: "outside" });
  const card = (version: string, revision: number) =>
    <MeetingShareCard api={sharing} meeting={meeting} notesVersion={version} editRevision={revision} />;
  const view = render(card("v1", 0));
  await screen.findByDisplayValue("old");
  view.rerender(card("v2", 1));
  expect(sendButton().disabled).toBe(true);
  expect(screen.queryByRole("alert")).toBeNull();
  await screen.findByDisplayValue("mine");
  expect(screen.queryByRole("alert")).toBeNull();
  view.rerender(card("v3", 1));
  await screen.findByDisplayValue("outside");
  expect(screen.getByRole("alert").textContent).toMatch(/notes changed/i);
});

it("explains a stale approval when the re-read supplies a new version", async () => {
  const sharing = api(fresh, vi.fn().mockRejectedValue(Error("conflict")));
  sharing.state = vi.fn().mockResolvedValueOnce({ ...fresh, notesVersion: "v1", text: "old" })
    .mockResolvedValue({ ...fresh, notesVersion: "v2", text: "new" });
  render(<MeetingShareCard api={sharing} meeting={meeting} />);
  await screen.findByDisplayValue("old");
  await act(async () => { fireEvent.click(sendButton()); });
  expect(screen.getByDisplayValue("new")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toMatch(/notes changed/i);
  expect(screen.queryByText(labels.meetingShareError)).toBeNull();
});

it("retains the approval marker only for the same legacy receipt during a refresh", async () => {
  const sending = { ...sentNotes, emails: [delivery("owner@example.com")] };
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue(sending);
  const sharing = api(fresh, approve);
  sharing.state = vi.fn().mockResolvedValueOnce(fresh)
    .mockResolvedValueOnce({ ...fresh, shared: sentNotes })
    .mockResolvedValue({ ...fresh, shared: { ...sentNotes, approvedAt: 2 } });
  const view = render(<MeetingShareCard api={sharing} meeting={meeting} />);
  await screen.findByLabelText(labels.meetingShareSummary);
  await act(async () => { fireEvent.click(sendButton()); });
  expect(screen.getByText("No PDF attached")).toBeTruthy();
  await act(async () => { view.rerender(<MeetingShareCard api={sharing} meeting={meeting} notesVersion="v1" />); });
  expect(screen.getByText(/^Sent to 1/)).toBeTruthy();
  expect(screen.getByText("No PDF attached")).toBeTruthy();
  await act(async () => { view.rerender(<MeetingShareCard api={sharing} meeting={meeting} notesVersion="v2" />); });
  expect(screen.queryByText("No PDF attached")).toBeNull();
});
