import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LocalMeeting, MeetingSharing, ShareState, SharedNotes } from "../data/localMeetings";
import { MeetingShareCard, SharePreferences } from "../screens/MeetingShare";
import { catalogs } from "../strings/catalog";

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
  const toggle = await screen.findByRole<HTMLInputElement>("checkbox", { name: labels.meetingShareAuto });
  expect(toggle.checked).toBe(true);
  await act(async () => { fireEvent.change(screen.getByLabelText(labels.meetingShareDefault), { target: { value: "me" } }); });
  expect(prefs.setSettings).toHaveBeenCalledWith({ ...settings, recipients: "me" });
});
