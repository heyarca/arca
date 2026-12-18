import assert from "node:assert/strict";
import { test } from "node:test";

import { MAX_KEYTERMS, sanitizeKeyterms, scribeSegments, type ScribeWord } from "./scribe-segments.ts";

const w = (text: string, start: number, end: number, speaker_id = "speaker_0"): ScribeWord =>
  ({ text, start, end, type: "word", speaker_id });
const sp = (start: number): ScribeWord => ({ text: " ", start, end: start, type: "spacing" });

test("scribeSegments: splits on speaker change, keeps original script", () => {
  const segs = scribeSegments([
    w("네", 0, 0.3), sp(0.3), w("좋아요", 0.4, 0.8),
    w("ありがとう", 0.9, 1.5, "speaker_1"), sp(1.5), w("ございます", 1.5, 2.0, "speaker_1"),
  ]);
  assert.deepEqual(segs, [
    { text: "네 좋아요", start: 0, end: 0.8, speaker: "speaker_0" },
    { text: "ありがとう ございます", start: 0.9, end: 2.0, speaker: "speaker_1" },
  ]);
});

test("scribeSegments: splits on long pause and sentence end, drops audio events", () => {
  const segs = scribeSegments([
    w("Done.", 0, 0.5), sp(0.5), w("Next", 0.6, 0.9),
    { text: "(laughter)", start: 1, end: 1.2, type: "audio_event" },
    w("item", 2.0, 2.3),
  ]);
  assert.deepEqual(segs.map((s) => s.text), ["Done.", "Next", "item"]);
});

test("sanitizeKeyterms: trims, dedupes, drops long and non-string, caps count", () => {
  assert.deepEqual(sanitizeKeyterms([" ARCA ", "ARCA", "", 3, "x".repeat(50), "TestFlight"]), ["ARCA", "TestFlight"]);
  assert.deepEqual(sanitizeKeyterms(["one two three four five six", "Open Claw"]), ["Open Claw"]);
  const many = Array.from({ length: 150 }, (_, i) => `term${i}`);
  assert.equal(sanitizeKeyterms(many).length, MAX_KEYTERMS);
});
