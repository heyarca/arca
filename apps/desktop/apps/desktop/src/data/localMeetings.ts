export type MeetingPhase = "queued" | "downloading" | "transcribing" | "transcriptReady" | "writing" | "saving" | "complete" | "failed";
export interface MeetingRow { people?: string[]; projects?: string[]; id: string; createdAt: number; phase: MeetingPhase; title: string | null; tldr: string | null; durationMs?: number; provider: string | null; model: string | null }
export interface Commitment { receipt?: string | null; who: string; what: string; due: string | null; segment: number; beneficiary: string | null; unclearWhose?: boolean; ownerConfirmed?: boolean }
export interface LocalMeeting extends Pick<MeetingRow, "id" | "createdAt" | "phase" | "provider" | "model"> {
  deviceOnly?: boolean;
  participants?: { name: string; email: string | null; source: "calendar" | "transcript" | "legacy"; personId: string | null; confirmed?: boolean }[];
  segments: { startMs: number; endMs: number; text: string; channel: string | null; speaker?: string; speakerNumber?: number; speakerUncertain?: boolean }[];
  notes: { writerModel?: string; title: string; tldr: string; topics: { title: string; body: string }[]; decisions: string[]; promises: Commitment[] } | null;
  durationMs: number; transcriptionMs: number; notesMs: number; error: string | null;
  transcription?: "local" | "elevenLabs" | "mixed";
  /** Parts of the recording that have audio but no transcript. */
  missing?: { startMs: number; endMs: number; channel: string | null }[];
  /** What the person can do about a saved transcript without notes. */
  nextStep?: "connectAi" | "chooseModel" | "tryAgain";
}
export type LocalIndex = { meetings: MeetingRow[]; promises: { id: string; createdAt: number; promise: Commitment }[] };
/** One per meeting, drawn once from the summary by the daemon; laid out and drawn in the app. */
export interface DiagramSpec {
  kind: "flow" | "owes" | "timeline" | "system";
  title: string;
  /** `ref` points at a part of the note: summary, decision:N, promise:N or topic:N. */
  nodes: { id: string; label: string; group?: string; ref?: string }[];
  edges: { from: string; to: string; label?: string }[];
}
/** A JPEG of the meeting window, `atMs` into the recording, with its on-device OCR text. */
export interface MeetingSnapshot { atMs: number; text: string }
/** The Brain ledger head of one receipted meeting promise. */
export type PromiseStateHead = { seq: number; status: string; dueAt: number | null; dueLocalDate: string | null; dueTimezone: string | null };
/** A proposed note correction: the exact section edits plus the change they make. */
export type NoteProposal = {
  revision: string;
  /** Hashline section edits; the daemon re-derives the result from them on apply. */
  edits: unknown;
  changes: { section: "summary" | "decision" | "topic"; index: number; before: string; after: string }[];
};
export type PersonRef = { name: string; email?: string | null };
export type LocalDetail = { notesVersion?: string; ownership?: OwnershipReceipt[]; meeting: LocalMeeting; localOnly?: boolean; downloaded: number; total: number; diagram?: DiagramSpec | null; diagramStale?: boolean; diagramNeedsDraw?: boolean; drawing?: boolean; snapshots?: MeetingSnapshot[]; speakers?: MeetingSpeakers | null; actionRevision?: string; noteModel?: MeetingModel | null; canResummarize?: boolean; canCorrectNotes?: boolean; noteCorrectionUndoable?: boolean; promiseStates?: Record<string, PromiseStateHead> };
export type OwnershipReceipt = { id: string; promiseId: string; action: string; reason: string;
  /** The line it was heard in, when the recording kept it. */
  segment?: number; quote?: string; receiptIds?: string[]; actions?: string[]; voice?: boolean; suggestedName?: string | null; meFirst?: boolean };
export type OwnershipAnswer = { receiptIds: string[] } & (
  | { answer: "mine" | "notTodo" }
  | { answer: "person"; personId: string }
  | { answer: "named"; personName: string }
);

export type MeetingConversation = { turns: { id: string; question: string; answer: string }[] };
export interface MeetingChat {
  read(meetingId: string, signal?: AbortSignal): Promise<MeetingConversation>;
  ask(meetingId: string, input: { id: string; after: string | null; question: string }): Promise<MeetingConversation>;
}

export type RecordingText = Pick<LocalMeeting, "createdAt" | "notes" | "segments">;
export type RecordingExport = { format: "md" | "txt"; title: string; text: string };
export type RecordingDeleteResult = "deleted" | "cleanupPending";
export type MeetingSpeaker = {
  id: string;
  name: string | null;
  edited: boolean;
  fallback: "microphone" | "system" | "mixed" | "numbered";
  number: number | null;
  uncertain?: boolean;
  /** Set when this one line was corrected by hand. */
  correctedFrom?: { number: number | null };
};
export type MeetingSpeakers = {
  revision: string;
  turns: MeetingSpeaker[];
  editable: boolean;
  resplit: "ready" | "processing" | "noAudio" | "noEngine" | "noTranscript";
};
export type SpeakerSplit =
  | { status: "split"; count: number }
  | { status: "noVoices" | "namesConflict" };

export type MeetingModel = { provider: string; model: string; allowMetered?: true };
/** The AI Gateway that manual meeting notes use. Its access token is write-only. `origin` is
 *  null when the saved setting cannot be read; saving a new one replaces it. */
export type MeetingGateway = { origin: string | null; custom: boolean; hasToken: boolean };
/** `origin: null` returns to this Mac's gateway; `token: ""` removes the saved token. */
export type MeetingGatewayUpdate = { origin: string | null; token?: string };
export type MeetingNotesRequest = { expectedRevision: string; expectedNoteModel: MeetingModel | null };
/** One recording's audio on disk, as the Storage page's Recordings section shows it. */
export interface RecordingAudioEntry { id: string; title: string | null; createdAt: number; bytes: number; eligible: boolean }
export type RecordingAudioStorage = {
  audioBytes: number; eligibleBytes: number;
  audioMeetings: number; eligibleMeetings: number;
  entries: RecordingAudioEntry[];
};
export type RecordingAudioCleanup = {
  removed: number; failed: number; bytesFreed: number;
  entries: { id: string; title: string | null; outcome: "removed" | "failed"; bytes: number }[];
};
/** The person's Markdown typed beside a recording, attached to that capture by owner and ID. */
export interface MeetingDraft { text: string; includeInNotes: boolean; updatedAt: number | null; }
export type LocalMeetingAudio = {
  /** Private Electron stream. This URL does not refer to a file path on the device. */
  url: string;
  durationSeconds: number;
  /** Source audio ranges on one timeline; ends are exclusive. */
  channelRangesSeconds: Partial<Record<"mic" | "system" | "import", { start: number; end: number }[]>>;
  /** Uniformly spaced peak amplitudes in [0, 1]. Empty when unavailable. */
  peaks: number[];
};
export type ScribeSettings = { scope: string | null; automatic: boolean };
/** `choice` is a language code, or null for Automatic. */
export type TranscriptionLanguage = { choice: string | null; languages: string[] };
export type RecordingTranscription = { transcription: "local" } | { transcription: "allowOnce"; scribeScope: string };

export type PrivateTransferKind = "audioSync" | "draftSync";
export type MeetingTransferDevice = { id: string; label: string; available: boolean };
export type MeetingTransferDevices = { devices: MeetingTransferDevice[]; canPair: boolean; pairingCode: string | null };
export interface MeetingDeviceTransfer {
  list(): Promise<MeetingTransferDevices>;
  start(label: string): Promise<MeetingTransferDevices>;
  revoke(id: string): Promise<MeetingTransferDevices>;
  allowOnce(input: { meeting: string; kind: PrivateTransferKind; id: string }): Promise<{ queued: boolean }>;
}
/** Invited, not observed: a guest here may never have joined. `name` is null when the calendar only has an address. */
export interface LiveEvent {
  title: string;
  people: { name: string | null; email: string | null }[];
  /** Names Memory already has, to pick from. */
  known?: string[];
  /** No calendar can be read because this Mac was never asked for access. */
  needsAccess?: boolean;
}
export interface LocalMeetings {
  deviceOnly?(id: string, on: boolean): Promise<{ deviceOnly: boolean }>;
  deviceTransfer?: MeetingDeviceTransfer;
  autoYes?: import("./autoYes").AutoYesApi;
  model?(): Promise<MeetingModel | null>;
  setModel?(choice: MeetingModel | null): Promise<MeetingModel | null>;
  gateway?(): Promise<MeetingGateway>;
  setGateway?(update: MeetingGatewayUpdate): Promise<MeetingGateway>;
  list(): Promise<LocalIndex>;
  library?(query?: string): Promise<MeetingRow[]>;
  detail(id: string): Promise<LocalDetail>;
  answerOwnership?(id: string, input: OwnershipAnswer): Promise<boolean>;
  /** Null if no local recording is playable. Independent of transcript and note status. */
  getAudio?(id: string, signal?: AbortSignal): Promise<LocalMeetingAudio | null>;
  /** Side-effect-free note and transcript read for the row context menu. */
  recordingText?(id: string): Promise<RecordingText>;
  /** Typed notes for this recording, local-only (GET/POST /v3/meetings/{id}/draft). */
  draft?: {
    read(id: string): Promise<MeetingDraft>;
    /** Empty text clears the draft; `includeInNotes` opts this recording's notes into note generation. */
    save(id: string, text: string, includeInNotes: boolean): Promise<MeetingDraft>;
  };
  /** The calendar event of the running recording, local-only (GET /v3/meetings/{id}/event). */
  liveEvent?: {
    read(id: string): Promise<LiveEvent | null>;
    /** Remember what to call this address, here and in later meetings. */
    name(email: string, name: string): Promise<void>;
    /** Shows the Mac's own Calendar permission prompt; started only by the person. */
    grantAccess(): Promise<unknown>;
  };
  saveTranscript?(request: RecordingExport): Promise<"saved" | "cancelled">;
  deleteRecording?(id: string): Promise<RecordingDeleteResult>;
  import(file: File, transcription?: RecordingTranscription): Promise<string>;
  retry(id: string, request: MeetingNotesRequest): Promise<string>;
  conversation?: MeetingChat;
  /** Generate notes from the saved transcript without rerunning ASR or sharing the notes. */
  resummarize?(id: string, request: MeetingNotesRequest): Promise<boolean>;
  /** Propose a user-directed correction; nothing is saved until applyNoteCorrection. */
  correctNote?(id: string, input: { expectedRevision: string; request: string }): Promise<NoteProposal>;
  applyNoteCorrection?(id: string, input: { revision: string; edits: unknown }): Promise<{ changed: boolean; revision: string }>;
  undoNoteCorrection?(id: string, input: { expectedRevision: string }): Promise<{ changed: boolean; revision: string }>;
  /** Correct one participant's name or email; the roster stays local to the meeting. */
  editParticipant?(id: string, input: { revision: string; from: PersonRef; to: PersonRef }): Promise<void>;
  removeParticipant?(id: string, input: { revision: string; from: PersonRef }): Promise<void>;
  /** Correct or clear one receipted promise's due date in the Brain ledger. */
  editPromiseDue?(id: string, input: { receipt: string; due: string | null; expectedSeq: number; editId: string }): Promise<PromiseStateHead>;
  renameSpeaker?(id: string, revision: string, speakerId: string, name: string, mine?: true): Promise<MeetingSpeakers>;
  /** Names one transcript line, or puts it back with null. Other lines keep their speaker. */
  correctSpeakerLine?(id: string, revision: string, segment: number, speakerId: string, name: string | null): Promise<void>;
  resplitSpeakers?(id: string, revision: string): Promise<SpeakerSplit>;
  /** Draw this meeting's diagram again (it is otherwise drawn once and kept). */
  redrawDiagram?(id: string): Promise<void>;
  /** The image address of one meeting snapshot (local, through the shell's proxy). */
  snapshotUrl?(id: string, atMs: number): string;
  deleteSnapshots?(id: string): Promise<void>;
  automatic(): Promise<boolean>;
  setAutomatic(enabled: boolean): Promise<boolean>;
  /** The language recordings are transcribed in, and the ones on offer. */
  language?(): Promise<TranscriptionLanguage>;
  setLanguage?(choice: string | null): Promise<string | null>;
  /** Configured Scribe scope and whether Auto Yes currently approves new recordings. */
  scribe?(): Promise<ScribeSettings>;
  /** Recording audio on disk for the active profile and what the saved policy can reclaim. */
  audioStorage?(): Promise<RecordingAudioStorage>;
  /** Applies the saved retention rule once, now. Never touches transcripts or notes. */
  cleanAudio?(): Promise<RecordingAudioCleanup>;
  /** Saved audio retention in days; 0 keeps audio until the user cleans it. */
  audioRetention?(): Promise<number>;
  setAudioRetention?(days: number): Promise<number>;
  share?: MeetingSharing;
}
export interface ShareDelivery { attachment?: PdfRecord | null; to: string; startedAt: number | null; sentAt: number | null; error: string | null; receipt: string | null }
export type ShareAccounts = [string | null, string | null];
export type PdfRecord = { name: string; bytes: number; notesVersion?: string };
export interface SharedNotes { legacyAttachment?: PdfRecord; accounts?: ShareAccounts | null; withAttachment?: boolean; leftOut?: number; approvedAt: number | null; subject: string; summary: string; emails: ShareDelivery[]; slack: ShareDelivery | null; attachment?: PdfRecord }
export interface ShareState { slackTeam?: string | null; gmailAddress?: string | null; accounts?: ShareAccounts; notesVersion?: string; leftOut?: number; shared: SharedNotes | null; recipients: string[]; slackChannel: string | null; autoSend: boolean; gmail: boolean; slack: boolean }
export interface ShareSettings { autoSend: boolean; recipients: "attendees" | "me"; slackChannel: string | null }
export interface SlackTargets { account?: string; connected: boolean; me: string | null; channels: { id: string; name: string }[] }
/** The meeting as a PDF, attached to each email (Slack gets the text only). */
export interface ShareAttachment { notesVersion?: string; name: string; /** base64 */ data: string }
export interface ShareApproval { reapproveLegacy?: true; accounts?: ShareAccounts; notesVersion?: string; subject: string; summary: string; recipients: string[]; slackChannel: string | null; send: boolean; attachment?: ShareAttachment }
/** Approve-and-send for finished notes. Nothing goes out without `approve`. */
export interface MeetingSharing {
  state(id: string): Promise<ShareState>;
  approve(id: string, approval: ShareApproval): Promise<SharedNotes>;
  settings(): Promise<ShareSettings>;
  setSettings(settings: ShareSettings): Promise<ShareSettings>;
  /** Starts connecting Gmail or Slack for this account on the server: the page to open in the browser. Rejects when that is not possible here. */
  connect?(toolkit: "GMAIL" | "SLACK"): Promise<{ url: string }>;
  slack(): Promise<SlackTargets>;
}
