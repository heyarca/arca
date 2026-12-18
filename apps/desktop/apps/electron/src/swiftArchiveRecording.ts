import { digest, isUUID, type Archive, type Asset } from "./legacyArchiveFormat";

type SwiftSpeaker = { key: string; name: string };

export type SwiftRecording = {
  sourceKey: string;
  title: string;
  createdAt: number;
  durationMs: number;
  summary: string;
  roughDraft: string;
  topics: { title: string; body: string }[];
  decisions: string[];
  segments: { startMs: number; endMs: number; channel: string | null; text: string; speaker?: SwiftSpeaker }[];
};

const invalid = (): never => { throw new Error("The Swift recording is incomplete or has unsupported data"); };
const row = (value: unknown): Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value)
  ? value as Record<string, unknown> : invalid();
const list = (value: unknown): unknown[] => Array.isArray(value) ? value : invalid();
const text = (value: unknown): string => typeof value === "string" ? value : invalid();
const optionalText = (value: unknown) => value == null ? "" : text(value);
const nonblank = (value: unknown) => {
  const label = optionalText(value);
  return label.trim() ? label : undefined;
};
const milliseconds = (value: unknown, multiplier = 1) => {
  if (typeof value !== "number" || !Number.isSafeInteger(Math.round(value * multiplier))) invalid();
  return Math.round((value as number) * multiplier);
};
const index = (rows: unknown) => new Map(list(rows).map(value => {
  const record = row(value);
  return [text(record.id).toLowerCase(), record];
}));
const findRow = (rows: ReturnType<typeof index>, id: unknown) => {
  if (!isUUID(id)) return invalid();
  return rows.get(id.toLowerCase()) ?? invalid();
};
const data = (value: unknown) => {
  if (value == null) return [];
  const json = new TextDecoder("utf-8", { fatal: true }).decode(Buffer.from(text(value), "base64"));
  return list(JSON.parse(json) as unknown);
};

export function swiftRecordingProjector(collections: Record<string, unknown>, archive: Archive) {
  const recordings = index(collections.RecordingSession);
  const notes = index(collections.SessionNote);
  const sourceSegments = index(collections.StoredSegment);
  const speakers = index(collections.SpeakerRecord);
  const sourceAudio = index(collections.AudioAsset);
  return (itemId: string) => {
    const source = findRow(recordings, itemId);
    const note = source.noteID == null ? {} : findRow(notes, source.noteID);
    const rawTitle = text(source.title);
    const title = rawTitle.trim() || "Imported Swift recording";
    const topics = data(note.relayTopicsJSON).map(value => {
      const topic = row(value);
      return { title: text(topic.title), body: text(topic.body) };
    });
    const enhanced = optionalText(note.enhancedMarkdown);
    if (enhanced.trim()) topics.push({ title: "Swift notes", body: enhanced });
    const segments = list(source.segmentIDs).map(id => {
      const segment = findRow(sourceSegments, id);
      const startMs = milliseconds(segment.start, 1000), endMs = milliseconds(segment.end, 1000);
      if (startMs < 0 || endMs < startMs) invalid();
      const speakerID = segment.speakerID;
      const speakerRecord = speakerID == null ? undefined : findRow(speakers, speakerID);
      const speakerKey = nonblank(segment.speakerKey);
      const name = nonblank(speakerRecord?.name) ?? nonblank(segment.relaySpeakerName) ?? speakerKey;
      // A display name can be shared by different speakers. Keep the archived identity when available.
      const speaker = name === undefined ? undefined : {
        key: speakerRecord ? `record:${text(speakerRecord.id).toLowerCase()}` : speakerKey ? `key:${speakerKey}` : `name:${name}`,
        name,
      };
      return { startMs, endMs, channel: optionalText(segment.channelRaw) || null, text: text(segment.text),
        ...(speaker && { speaker }) };
    }).sort((a, b) => a.startMs - b.startMs);
    const tracks = new Map<string, { channel: string; asset: Asset }>();
    for (const id of list(source.audioAssetIDs)) {
      const audio = findRow(sourceAudio, id);
      if (audio.fileID == null) continue;
      const key = text(audio.fileID).toLowerCase();
      const asset = archive.assets.get(key);
      if (!asset || asset.kind !== "audio") return invalid();
      const channel = text(audio.channelRaw);
      if (tracks.has(key) && tracks.get(key)?.channel !== channel) invalid();
      tracks.set(key, { channel, asset });
    }
    const durationMs = milliseconds(source.duration, 1000);
    if (durationMs < 0) invalid();
    const recording: SwiftRecording = {
      sourceKey: digest(Buffer.from(JSON.stringify([archive.summary.account.id, text(source.directoryName)]))),
      title, createdAt: milliseconds(source.createdAt), durationMs,
      summary: optionalText(note.summaryMarkdown), roughDraft: optionalText(note.roughMarkdown), topics,
      decisions: data(note.decisionsJSON).map(text), segments,
    };
    return { recording, tracks: [...tracks.values()] };
  };
}
