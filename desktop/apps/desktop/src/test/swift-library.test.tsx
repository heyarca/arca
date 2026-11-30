import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { Library } from "../screens/Library";
import type { DesktopData, Meeting, MeetingList, MeetingSummary } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import type { RecordingStatus } from "../data/recording";
import { catalogs } from "../strings/catalog";
import { fixtureData, meeting, relayConnection } from "./fixtures";

const labels = catalogs.en;
beforeEach(() => vi.clearAllMocks());

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const summary = (fields: Partial<MeetingSummary> & { uid: string; title: string }): MeetingSummary => ({
  createdAt: minutesAgo(30), updatedAt: minutesAgo(30), stateRaw: "ready", sourceRaw: "voiceMemo",
  duration: 90, meetingApp: null, ...fields,
});
const designReview = summary({ uid: "design-review", title: "Design review", sourceRaw: "macMeeting", meetingApp: "Zoom", duration: 600 });
const standup = summary({ uid: "standup", title: "Weekly standup", createdAt: minutesAgo(30 * 24 * 60 + 30) });
const withList = (meetings: MeetingSummary[] | null, kind: "ready" | "offline" | "empty" = "ready"): MeetingList =>
  kind === "offline" ? { kind: "offline", meetings } : kind === "empty" ? { kind: "empty" } : { kind: "ready", meetings: meetings ?? [] };

function relayStub(): ReturnType<typeof useRelay> {
  return {
    state: { status: "attached", connection: relayConnection },
    generation: 3, busy: false, stale: false, configured: true, issue: null,
    accept: () => true, readFailure: () => false,
  } as unknown as ReturnType<typeof useRelay>;
}

function relayStubAt(generation: number, login: string, fullName: string): ReturnType<typeof useRelay> {
  return {
    state: { status: "attached", connection: { account: { login }, repository: { fullName } } },
    generation, busy: false, stale: false, configured: true, issue: null,
    accept: () => true, readFailure: () => false,
  } as unknown as ReturnType<typeof useRelay>;
}

function listData(list: MeetingList): DesktopData {
  return fixtureData({ listMeetings: async () => ({ generation: 3, value: list }) });
}

function detailData(uid: string, title: string): DesktopData["readMeeting"] {
  return async () => ({
    generation: 3,
    value: { kind: "ready", meeting: { ...meeting, summary: { ...meeting.summary, uid, title } } },
  });
}

function renderLibrary(props: {
  data: DesktopData; onRecord?: () => void; openProfile?: () => void; recording?: RecordingStatus;
}) {
  return render(<Library data={props.data} relay={relayStub()} openProfile={props.openProfile ?? (() => {})}
    onRecord={props.onRecord} recording={props.recording} />);
}

it("keeps the list column and the empty stage with setup status before sync", () => {
  const openProfile = vi.fn();
  render(<Library data={fixtureData()} relay={null} openProfile={openProfile} />);
  expect(screen.getByRole("heading", { name: labels.library })).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.noRepo })).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.setUpSync })).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.libraryUiPickRecording })).toBeTruthy();
  expect(screen.queryByRole("button", { name: labels.record })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.setUpSync }));
  expect(openProfile).toHaveBeenCalledExactlyOnceWith(expect.anything());
});

it("keeps the record action out of the stage and in the empty-list card", async () => {
  const onRecord = vi.fn();
  renderLibrary({ data: listData(withList(null, "empty")), onRecord });
  const card = within((await screen.findByText(labels.libraryUiEmptyList)).parentElement as HTMLElement);
  expect(card.getByRole("button", { name: labels.record })).toBeTruthy();
  expect(screen.getAllByRole("button", { name: labels.record })).toHaveLength(1);
  expect(screen.getByRole("heading", { name: labels.libraryUiPickRecording })).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: labels.record }));
  expect(onRecord).toHaveBeenCalledExactlyOnceWith(expect.anything());
});

it("groups recordings by day and searches titles, sources, and apps", async () => {
  renderLibrary({ data: listData(withList([designReview, standup])) });
  const row = await screen.findByRole("button", { name: /Design review/ });
  expect(row.textContent).toContain("Zoom");
  expect(screen.getByRole("button", { name: /Weekly standup/ }).textContent).toContain("Voice memo");
  expect(screen.getByRole("heading", { name: new RegExp(`^${labels.today}`) })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: labels.libraryUiSearch }));
  const field = screen.getByRole("searchbox");
  fireEvent.change(field, { target: { value: "design" } });
  expect(screen.queryByRole("button", { name: /Weekly standup/ })).toBeNull();
  expect(screen.getByRole("button", { name: /Design review/ })).toBeTruthy();
  fireEvent.change(field, { target: { value: "zoom" } });
  expect(screen.getByRole("button", { name: /Design review/ })).toBeTruthy();
  fireEvent.change(field, { target: { value: "voice memo" } });
  expect(screen.getByRole("button", { name: /Weekly standup/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Design review/ })).toBeNull();
  fireEvent.change(field, { target: { value: "zzz-nothing" } });
  expect(screen.getByText(labels.libraryUiNoMatch)).toBeTruthy();
  fireEvent.keyDown(field, { key: "Escape" });
  expect(screen.queryByRole("searchbox")).toBeNull();
  expect(screen.getByRole("button", { name: /Weekly standup/ })).toBeTruthy();
  expect(screen.getByRole("button", { name: /Design review/ })).toBeTruthy();
});

it("keeps a filtered-out meeting on stage and retires it when the list loses it", async () => {
  const listMeetings = vi.fn<DesktopData["listMeetings"]>()
    .mockResolvedValueOnce({ generation: 3, value: withList([designReview, standup]) })
    .mockResolvedValue({ generation: 3, value: withList([standup]) });
  const data = fixtureData({ listMeetings, readMeeting: detailData(designReview.uid, designReview.title) });
  const view = renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  expect(await screen.findByRole("heading", { name: /Design review/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.libraryUiSearch }));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "zzz" } });
  expect(screen.getByText(labels.libraryUiNoMatch)).toBeTruthy();
  expect(screen.getByRole("heading", { name: /Design review/ })).toBeTruthy();
  view.rerender(<Library data={fixtureData({ listMeetings, readMeeting: detailData(designReview.uid, designReview.title) })}
    relay={relayStub()} openProfile={() => {}} />);
  expect(await screen.findByRole("heading", { name: labels.libraryUiPickRecording })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: /Design review/ })).toBeNull();
});

it("shows notes first and the transcript behind its tab", async () => {
  const live: typeof meeting.segments[number] = {
    text: "지금 말씀드릴게요.", start: 20, end: 22, channelRaw: "microphone",
    speakerName: null, speakerKey: "speaker_2", isFinal: false,
  };
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: async () => ({
      generation: 3,
      value: { kind: "ready", meeting: { ...meeting, segments: [meeting.segments[0]!, live] } },
    }),
  });
  renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  expect(await screen.findByText(/Example notes/)).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.summary })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: labels.transcript })).toBeNull();
  fireEvent.click(screen.getByRole("tab", { name: labels.transcript }));
  expect(screen.getByRole("heading", { name: labels.transcript })).toBeTruthy();
  expect(screen.getByText("Example colleague")).toBeTruthy();
  expect(screen.getByText("0:11")).toBeTruthy();
  expect(screen.getByText("speaker_2")).toBeTruthy();
  expect(screen.getByText("0:20")).toBeTruthy();
  expect(screen.getByText(labels.libraryUiLive)).toBeTruthy();
  expect(screen.getByText("2 speakers")).toBeTruthy();
});

it("shows the localized missing-transcript state", async () => {
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: async () => ({ generation: 3, value: { kind: "ready", meeting: { ...meeting, segments: [] } } }),
  });
  renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  fireEvent.click(await screen.findByRole("tab", { name: labels.transcript }));
  expect(await screen.findByText(labels.noTranscript)).toBeTruthy();
  expect(screen.queryByRole("heading", { name: labels.transcript })).toBeNull();
});

it("marks the running capture from the shell inside the first day group", async () => {
  const live: RecordingStatus = { phase: "recording", elapsedMs: 3200, sessionId: "s", recoverable: false, generation: 7 };
  const view = renderLibrary({ data: listData(withList([designReview, standup])), recording: live });
  expect(await screen.findByText(labels.libraryUiRecordingNow)).toBeTruthy();
  expect(screen.getByText(labels.libraryUiThisMac)).toBeTruthy();
  const paused: RecordingStatus = { ...live, phase: "paused" };
  view.rerender(<Library data={listData(withList([designReview, standup]))} relay={relayStub()}
    openProfile={() => {}} recording={paused} />);
  expect(screen.getAllByText(labels.libraryUiPaused).length).toBeGreaterThan(0);
  view.rerender(<Library data={listData(withList([designReview, standup]))} relay={relayStub()}
    openProfile={() => {}} />);
  expect(screen.queryByText(labels.libraryUiRecordingNow)).toBeNull();
});

it("offers the Swift empty-list card with its record pill while the repository is empty", async () => {
  const onRecord = vi.fn();
  renderLibrary({ data: listData(withList(null, "empty")), onRecord });
  const card = within((await screen.findByText(labels.libraryUiEmptyList)).parentElement as HTMLElement);
  fireEvent.click(card.getByRole("button", { name: labels.record }));
  expect(onRecord).toHaveBeenCalledExactlyOnceWith(expect.anything());
  expect(screen.queryByText(labels.emptyMeetings)).toBeNull();
});

it("keeps the offline cache strip and list together", async () => {
  renderLibrary({ data: listData(withList([designReview], "offline")) });
  expect(await screen.findByText(labels.offline)).toBeTruthy();
  expect(screen.getByText(labels.offlineCached)).toBeTruthy();
  expect(screen.getByRole("button", { name: /Design review/ })).toBeTruthy();
});

it("renders the note sections in the Swift card grid with real actions only", async () => {
  const full: Meeting = {
    ...meeting,
    summaryMarkdown: "The recap goes to Rowan on Friday.\n\n- Draft deck is attached.\n- Budget sheet follows.",
    roughMarkdown: "Ask about the handoff.",
    decisions: ["Rowan reviews the draft by Friday.", "Juniper sends the recap."],
    actionItems: [
      { id: null, text: "Send the recap", assigneeName: "Juniper", due: null, dueText: "Nov 28", todoTaskUID: "task-1", calendarEventID: null },
      { id: null, text: "Review the deck", assigneeName: null, due: null, dueText: null, todoTaskUID: null, calendarEventID: null },
    ],
    omittedNoteSections: [],
  };
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: async () => ({ generation: 3, value: { kind: "ready", meeting: full } }),
  });
  renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  expect(await screen.findByText("The recap goes to Rowan on Friday.")).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.summary })).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.libraryUiDiscussion })).toBeTruthy();
  expect(screen.getByText("Draft deck is attached.")).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.decisions })).toBeTruthy();
  expect(screen.getByText("2 decisions")).toBeTruthy();
  expect(screen.getByText("Decision 1")).toBeTruthy();
  expect(screen.getByText("Decision 2")).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.libraryUiActionItems })).toBeTruthy();
  expect(screen.getByText("Send the recap")).toBeTruthy();
  expect(screen.getByText("Juniper · Nov 28")).toBeTruthy();
  expect(screen.getByText(labels.libraryUiOwnerToConfirm)).toBeTruthy();
  expect(screen.getByText(labels.libraryUiInActions)).toBeTruthy();
  expect(screen.getByRole("heading", { name: labels.myNotes })).toBeTruthy();
  expect(screen.getByText("Ask about the handoff.")).toBeTruthy();
  expect(screen.queryByText(labels.noNotes)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.libraryUiReadTranscript }));
  expect(screen.getByRole("heading", { name: labels.transcript })).toBeTruthy();
});

it("moves the selection with the arrow keys and clamps at the ends", async () => {
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview, standup]) }),
    readMeeting: async (uid) => ({
      generation: 3,
      value: { kind: "ready", meeting: { ...meeting, summary: { ...meeting.summary, uid,
        title: uid === designReview.uid ? designReview.title : standup.title } } },
    }),
  });
  renderLibrary({ data });
  const first = await screen.findByRole("button", { name: /Design review/ });
  const second = screen.getByRole("button", { name: /Weekly standup/ });
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(first.getAttribute("aria-current")).toBe("true");
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(second.getAttribute("aria-current")).toBe("true");
  expect(first.getAttribute("aria-current")).toBeNull();
  fireEvent.keyDown(second, { key: "ArrowDown" });
  expect(second.getAttribute("aria-current")).toBe("true");
  fireEvent.keyDown(second, { key: "ArrowUp" });
  expect(first.getAttribute("aria-current")).toBe("true");
  fireEvent.keyDown(first, { key: "ArrowUp" });
  expect(first.getAttribute("aria-current")).toBe("true");
});

it("copies the note card markdown and the Swift transcript format", async () => {
  const copyMarkdownCode = vi.fn(fixtureData().copyMarkdownCode);
  const data = fixtureData({
    copyMarkdownCode,
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: async () => ({
      generation: 3,
      value: { kind: "ready", meeting: { ...meeting, summaryMarkdown: null, roughMarkdown: "Ask about the handoff." } },
    }),
  });
  renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Copy My notes" }));
  await waitFor(() => expect(copyMarkdownCode).toHaveBeenCalledExactlyOnceWith("Ask about the handoff."));
  fireEvent.click(await screen.findByRole("tab", { name: labels.transcript }));
  fireEvent.click(await screen.findByRole("button", { name: "Copy Transcript" }));
  await waitFor(() => expect(copyMarkdownCode)
    .toHaveBeenCalledWith("# Synthetic planning session\n\n**Example colleague**: 범위를 확인했어요."));
  expect(screen.queryByText(labels.copyError)).toBeNull();
});

// The tabs died once before as full-width rows because the transcript rows
// reused the segment class; the stylesheet keeps them split.
it("keeps the tablist a capsule row and the transcript turns separate", async () => {
  const fs = await import("node:fs/promises");
  const path = await import("node:path");
  const stylesheet = await fs.readFile(path.resolve(process.cwd(), "src/styles/swift-library.css"), "utf8");
  expect(stylesheet).toMatch(/\.swiftLib-tabs\s*\{[^}]*display:\s*flex/);
  expect(stylesheet).toMatch(/\.swiftLib-turn\s*\{/);
  expect(stylesheet.match(/^\.swiftLib-segment \{/gm)).toHaveLength(1);
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: detailData(designReview.uid, designReview.title),
  });
  renderLibrary({ data });
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  expect((await screen.findByRole("tablist")).className).toContain("swiftLib-tabs");
});

it("never re-reads the previous repository's UID under the replacement scope", async () => {
  const readMeeting = vi.fn(async () => ({ generation: 4, value: { kind: "ready" as const, meeting } }));
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting,
  });
  const show = (generation: number, login: string, repo: string) => (
    <Library data={data} relay={relayStubAt(generation, login, repo)} openProfile={() => {}} />
  );
  const view = render(show(3, "alice", "alice/notes"));
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  await waitFor(() => expect(readMeeting).toHaveBeenCalledExactlyOnceWith("design-review"));
  view.rerender(show(4, "bob", "bob/notes"));
  expect(await screen.findByRole("heading", { name: labels.libraryUiPickRecording })).toBeTruthy();
  expect(readMeeting).toHaveBeenCalledTimes(1);
});

it("replaces the reading side with the recording stage on the shell request", async () => {
  const data = fixtureData({
    listMeetings: async () => ({ generation: 3, value: withList([designReview]) }),
    readMeeting: detailData(designReview.uid, designReview.title),
  });
  const live: RecordingStatus = { phase: "recording", elapsedMs: 3200, sessionId: "s", recoverable: false, generation: 7 };
  const show = (request: number, status: RecordingStatus) => (
    <Library data={data} relay={relayStub()} openProfile={() => {}} recording={status} recordingRequest={request} />
  );
  const view = render(show(1, live));
  fireEvent.click(await screen.findByRole("button", { name: /Design review/ }));
  expect(await screen.findByRole("heading", { name: /Design review/ })).toBeTruthy();
  view.rerender(show(2, live));
  expect(await screen.findByText(labels.recordBadgeRecording)).toBeTruthy();
  expect(screen.getByRole("timer").textContent).toBe("0:03");
  expect(screen.queryByRole("heading", { name: /Design review/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Design review/ }));
  expect(await screen.findByRole("heading", { name: /Design review/ })).toBeTruthy();
  view.rerender(show(2, { ...live, phase: "idle", elapsedMs: 0 }));
  expect(await screen.findByRole("heading", { name: /Design review/ })).toBeTruthy();
  expect(screen.queryByRole("timer")).toBeNull();
});

it("keeps the stage without sync and shows the live row in an empty repository", async () => {
  const live: RecordingStatus = { phase: "recording", elapsedMs: 1500, sessionId: "s", recoverable: false, generation: 7 };
  render(<Library data={listData(withList(null, "empty"))} relay={relayStub()} openProfile={() => {}}
    recording={live} recordingRequest={1} />);
  expect(screen.getByText(labels.recordBadgeRecording)).toBeTruthy();
  expect(await screen.findByText(labels.libraryUiRecordingNow)).toBeTruthy();
  expect(screen.queryByText(labels.libraryUiEmptyList)).toBeNull();
});

it("shows the recording stage without sync", () => {
  const live: RecordingStatus = { phase: "recording", elapsedMs: 1500, sessionId: "s", recoverable: false, generation: 7 };
  render(<Library data={fixtureData()} relay={null} openProfile={() => {}} recording={live} recordingRequest={1} />);
  expect(screen.getByText(labels.recordBadgeRecording)).toBeTruthy();
  expect(screen.getByRole("button", { name: labels.setUpSync })).toBeTruthy();
  expect(screen.getByRole("timer").textContent).toBe("0:01");
});
