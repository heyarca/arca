import { expect, it } from "vitest";
import { digest, parseArchive } from "./legacyArchiveFormat";
import { swiftRecordingProjector } from "./swiftArchiveRecording";

const id = (n: number) => `abcdef00-0000-4000-8000-${String(n).padStart(12, "0")}`;

it("keeps Swift speaker identities and labels on the right turns after sorting", () => {
  const bytes = Buffer.alloc(0);
  const archive = parseArchive(Buffer.from(JSON.stringify({
    schema: 1, source: "swiftMac", account: { id: "fixture", name: "Fixture", email: "owner@example.test" },
    entries: [], dispositions: [], createdAt: 1000,
    files: [{ id: id(1), kind: "records", name: "records.json", size: bytes.length, sha256: digest(bytes) }],
  })));
  const turn = (n: number, start: number, text: string, speaker: Record<string, unknown> = {}) => ({
    id: id(n), start, end: start + 1, channelRaw: "mixed", text, ...speaker,
  });
  const related = { speakerID: id(2).toUpperCase(), relaySpeakerName: "Old label", speakerKey: "legacy-key" };
  const collections = {
    RecordingSession: [{ id: id(4), title: "Imported", directoryName: "fixture-meeting", createdAt: 1000, duration: 9,
      audioAssetIDs: [], segmentIDs: [id(7), id(5), id(6), id(8), id(9), id(10), id(11)] }],
    AudioAsset: [], SessionNote: [],
    SpeakerRecord: [
      { id: id(2), name: "Rae", email: "rae@example.test", embeddingData: "AAAA" },
      { id: id(3), name: "Rae" },
    ],
    StoredSegment: [
      turn(6, 1, "Same words", { speakerID: id(3), speakerKey: "legacy-key" }),
      turn(5, 1, "Same words", related),
      turn(7, 6, "Related again", { speakerID: id(2), speakerKey: "other-legacy-key" }),
      turn(8, 2, "Relay label", { speakerKey: "voice-3", relaySpeakerName: "Jordan" }),
      turn(9, 3, "Key only", { speakerKey: "voice-3", relaySpeakerName: " " }),
      turn(10, 4, "Name only", { relaySpeakerName: "Jordan" }),
      turn(11, 5, "No attribution", { speakerKey: " " }),
    ],
  };
  const { recording } = swiftRecordingProjector(collections, archive)(id(4));
  expect(recording.segments).toEqual([
    { startMs: 1000, endMs: 2000, channel: "mixed", text: "Same words", speaker: { key: `record:${id(2)}`, name: "Rae" } },
    { startMs: 1000, endMs: 2000, channel: "mixed", text: "Same words", speaker: { key: `record:${id(3)}`, name: "Rae" } },
    { startMs: 2000, endMs: 3000, channel: "mixed", text: "Relay label", speaker: { key: "key:voice-3", name: "Jordan" } },
    { startMs: 3000, endMs: 4000, channel: "mixed", text: "Key only", speaker: { key: "key:voice-3", name: "voice-3" } },
    { startMs: 4000, endMs: 5000, channel: "mixed", text: "Name only", speaker: { key: "name:Jordan", name: "Jordan" } },
    { startMs: 5000, endMs: 6000, channel: "mixed", text: "No attribution" },
    { startMs: 6000, endMs: 7000, channel: "mixed", text: "Related again", speaker: { key: `record:${id(2)}`, name: "Rae" } },
  ]);
  expect(JSON.stringify(recording)).not.toContain("@example.test");
});
