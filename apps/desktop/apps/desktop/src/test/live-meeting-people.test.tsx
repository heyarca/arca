import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LiveEvent, LocalMeetings } from "../data/localMeetings";
import type { LiveRecordingStatus } from "../data/recording";
import { LiveCaptureStage } from "../screens/LiveCapture";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const recording: LiveRecordingStatus = { phase: "recording", elapsedMs: 1000, sessionId: "capture-1", recoverable: false, generation: 1, live: null };
const weekly: LiveEvent = {
  title: "Weekly sync",
  people: [{ name: null, email: "rowan77@example.com" }, { name: "Juniper", email: "i@example.com" }, { name: "Guest", email: null }],
  known: ["Rowan Kim"],
};
const nameButton = (person: string) => labels.liveInvitedName.replace("{person}", person);

function stage(read: () => Promise<LiveEvent | null>, name = vi.fn(async () => {}), grantAccess = vi.fn(async () => {})) {
  const api = { list: vi.fn(), detail: vi.fn(), import: vi.fn(), retry: vi.fn(), automatic: vi.fn(), setAutomatic: vi.fn(),
    liveEvent: { read: vi.fn(read), name, grantAccess } } satisfies LocalMeetings;
  return { api, name, view: render(<LiveCaptureStage api={api} recording={recording} />) };
}

it("titles the running recording with its event and lists who was invited", async () => {
  const { api, view } = stage(async () => weekly);
  expect(await screen.findByRole("heading", { name: "Weekly sync" })).toBeTruthy();
  expect(screen.getByRole("region", { name: labels.liveInvited }).textContent).toContain("rowan77@example.com");
  expect(screen.getByText("Juniper")).toBeTruthy();
  // Without an address there is nothing to remember a name for.
  expect(screen.getByText("Guest").closest("button")).toBeNull();
  // The status poll must not read the calendar again.
  view.rerender(<LiveCaptureStage api={api} recording={{ ...recording, elapsedMs: 2000 }} />);
  expect(api.liveEvent.read).toHaveBeenCalledOnce();
});

it("asks who an address is and shows the name once it is saved", async () => {
  const { name } = stage(async () => weekly);
  fireEvent.click(await screen.findByRole("button", { name: nameButton("rowan77@example.com") }));
  fireEvent.change(screen.getByRole("combobox"), { target: { value: " Rowan Kim " } });
  await act(async () => fireEvent.click(screen.getByRole("button", { name: labels.meetingSpeakerSave })));
  expect(name).toHaveBeenCalledWith("rowan77@example.com", "Rowan Kim");
  expect(document.activeElement).toBe(screen.getByRole("button", { name: labels.liveInvitedRename.replace("{person}", "Rowan Kim") }));
  expect(screen.queryByRole("combobox")).toBeNull();
});

it("returns to the address when naming it is cancelled", async () => {
  stage(async () => weekly);
  const address = await screen.findByRole("button", { name: nameButton("rowan77@example.com") });
  fireEvent.click(address);
  expect(document.activeElement).toBe(screen.getByRole("combobox"));
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Escape" });
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(document.activeElement).toBe(address);
});

it("keeps the typed name when saving fails", async () => {
  stage(async () => weekly, vi.fn(async () => { throw new Error("offline"); }));
  fireEvent.click(await screen.findByRole("button", { name: nameButton("rowan77@example.com") }));
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "Rowan" } });
  const save = screen.getByRole("button", { name: labels.meetingSpeakerSave });
  save.focus();
  await act(async () => fireEvent.click(save));
  expect(screen.getByRole("alert").textContent).toBe(labels.liveInvitedFailed);
  expect(document.activeElement).toBe(screen.getByRole("combobox"));
  expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("Rowan");
});

it.each([["no event", async () => null], ["an unreadable calendar", async () => { throw new Error("denied"); }]])(
  "records as before with %s", async (_, read) => {
    const { api } = stage(read);
    await waitFor(() => expect(api.liveEvent.read).toHaveBeenCalled());
    expect(screen.getByRole("heading", { name: labels.libraryUiRecordingNow })).toBeTruthy();
    expect(screen.queryByRole("region", { name: labels.liveInvited })).toBeNull();
  });

it("offers the calendar permission only until it is granted, then shows the event", async () => {
  let granted = false;
  const { api } = stage(async () => granted ? weekly : { title: "", people: [], needsAccess: true });
  const grant = await screen.findByRole("button", { name: labels.calendarDraftGrant });
  expect(screen.getByRole("heading", { name: labels.libraryUiRecordingNow })).toBeTruthy();
  expect(api.liveEvent.grantAccess).not.toHaveBeenCalled();
  granted = true;
  await act(async () => fireEvent.click(grant));
  expect(api.liveEvent.grantAccess).toHaveBeenCalledOnce();
  expect(screen.getByRole("heading", { name: "Weekly sync" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.calendarDraftGrant })).toBeNull();
});

it("says so when the calendar does not answer the permission request, and lets you ask again", async () => {
  const grantAccess = vi.fn(async () => {}).mockRejectedValueOnce(new Error("offline"));
  stage(async () => ({ title: "", people: [], needsAccess: true }), undefined, grantAccess);
  const grant = await screen.findByRole<HTMLButtonElement>("button", { name: labels.calendarDraftGrant });
  await act(async () => fireEvent.click(grant));
  expect(screen.getByRole("alert").textContent).toBe(labels.calendarDraftUnavailable);
  expect(grant.disabled).toBe(false);
  await act(async () => fireEvent.click(grant));
  expect(grantAccess).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("alert")).toBeNull();
});
