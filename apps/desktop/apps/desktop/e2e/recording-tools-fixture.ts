import type { DesktopData } from "../src/data/contract";
import type { LocalMeeting, LocalMeetings, MeetingConversation, MeetingSpeakers, RecordingExport } from "../src/data/localMeetings";
import { recordingAudio } from "./recordings-audio-fixture";

export function recordingToolsFixture(original: LocalMeeting) {
  const audio = recordingAudio();
  const title = "Synthetic release handoff";
  const failedTitle = "Synthetic notes failure";
  const goodId = "tools-ready";
  const failedId = "tools-failed";
  let speaker: MeetingSpeakers = {
    revision: "speaker-v1", editable: true, resplit: "ready", turns: [
      { id: "source:mic", name: null, edited: false, fallback: "microphone", number: null },
      { id: "source:system", name: null, edited: false, fallback: "system", number: null },
    ],
  };
  let revision = "note-v1";
  let conversation: MeetingConversation = { turns: [] };
  let meeting: LocalMeeting = {
    ...original, id: goodId, durationMs: 16_000, provider: null, model: null,
    notes: { title, tldr: "Original synthetic summary.", decisions: ["Start on Friday."], promises: [], topics: [] },
    segments: [
      { startMs: 2000, endMs: 3000, channel: "mic", text: "Migrate the synthetic report." },
      { startMs: 4000, endMs: 5000, channel: "system", text: "Friday works for the fixture." },
    ],
  };
  const failed = { ...meeting, id: failedId, phase: "failed", notes: null, error: "Synthetic note generation failure." } as const;
  const events = { reads: [] as string[], asks: [] as { id: string; question: string }[], summaries: [] as string[][],
    renames: [] as string[][], copies: [] as string[], shares: [] as string[], saves: [] as RecordingExport[], removes: [] as string[] };
  const log = window as Window & { recordingFixtureEvents?: typeof events };
  log.recordingFixtureEvents = events;
  const rows = () => [meeting, failed].filter(item => !events.removes.includes(item.id)).map(item => ({
    id: item.id, createdAt: item.createdAt, provider: null, model: null, phase: item.phase,
    title: item.id === goodId ? title : failedTitle, tldr: item.notes?.tldr ?? null,
  }));
  const api: LocalMeetings = {
    list: async () => ({ meetings: rows(), promises: [] }),
    library: async () => rows(),
    detail: async (id) => ({ meeting: id === goodId ? meeting : failed, total: 0, downloaded: 0,
      speakers: id === goodId ? speaker : null, actionRevision: revision, noteModel: null, canResummarize: true }),
    getAudio: async () => audio,
    recordingText: async (id) => id === goodId ? meeting : failed,
    import: async () => { throw new Error("fixture: imports are not supported"); },
    retry: async () => { throw new Error("fixture: retries are not supported"); },
    automatic: async () => true, setAutomatic: async (value) => value,
    conversation: {
      read: async (id) => { events.reads.push(id); return conversation; },
      ask: async (id, request) => {
        events.asks.push({ id, question: request.question });
        conversation = { turns: [...conversation.turns, { id: request.id, question: request.question, answer: "The team agreed to start on **Friday**." }] };
        return conversation;
      },
    },
    resummarize: async (id, version) => {
      events.summaries.push([id, version.expectedRevision]);
      revision = "note-v2";
      meeting = { ...meeting, notes: { ...meeting.notes!, tldr: "Updated synthetic summary." } };
      return true;
    },
    renameSpeaker: async (id, version, speakerId, name) => {
      events.renames.push([id, version, speakerId, name]);
      speaker = { ...speaker, revision: "speaker-v2", turns: speaker.turns.map(turn => turn.id === speakerId ? { ...turn, edited: true, name } : turn) };
      meeting = { ...meeting, segments: meeting.segments.map((segment, i) => ({ ...segment, speaker: speaker.turns[i]?.name ?? undefined })) };
      return speaker;
    },
    resplitSpeakers: async () => ({ status: "noVoices" }),
    saveTranscript: async (request) => { events.saves.push(request); return request.format === "md" ? "cancelled" : "saved"; },
    deleteRecording: async (id) => { events.removes.push(id); return "deleted"; },
  };
  const data: Pick<DesktopData, "copyMarkdownCode" | "shareText"> = {
    copyMarkdownCode: async (value) => { events.copies.push(value); },
    shareText: async (value) => { events.shares.push(value); },
  };
  return { api, data };
}
