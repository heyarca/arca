import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { AudioPreflightError, decodeCanonicalAudio } from "./canonical-audio.ts";

const ffmpeg = process.env.ARCA_AUDIO_TEST_FFMPEG;
const appleFixture = process.env.ARCA_AUDIO_TEST_APPLE_FIXTURE;

test("native FFmpeg canonicalizes synthetic AVFoundation AAC and retains trailing silence", {
  skip: !ffmpeg || !appleFixture ? "requires the generated Apple fixture and installed FFmpeg" : false,
}, async () => {
  const input = await readFile(appleFixture!);
  const source = new File([Uint8Array.from(input)], "synthetic.m4a");
  const signal = new AbortController().signal;
  const command = { executable: ffmpeg!, prefix: [] };
  const normalized = await decodeCanonicalAudio(source, signal, command);
  const wav = Buffer.from(await normalized.file.arrayBuffer());
  assert.equal(normalized.file.type, "audio/wav");
  assert.equal(wav.toString("ascii", 0, 4), "RIFF");
  assert.equal(wav.readUInt16LE(22), 1);
  assert.equal(wav.readUInt32LE(24), 16_000);
  assert.equal(wav.readUInt16LE(34), 16);
  assert.equal(wav.readUInt32LE(40), wav.length - 44);
  const samples = (wav.length - 44) / 2;
  assert.ok(samples > 32_000 && samples < 36_000);
  assert.ok(normalized.seconds >= samples / 16_000 && normalized.seconds - samples / 16_000 < 0.001);
  const peak = Array.from({ length: 3200 }, (_, i) => Math.abs(wav.readInt16LE(wav.length - (i + 1) * 2))).reduce((a, b) => Math.max(a, b));
  assert.ok(peak < 32, "canonical WAV retains the trailing quiet samples");
  await assert.rejects(() => decodeCanonicalAudio(source, signal, command, { wallMs: 12_000, outputBytes: 1000 }),
    (err) => err instanceof AudioPreflightError && err.status === 413);
  await assert.rejects(() => decodeCanonicalAudio(source, signal, command, { wallMs: 1, outputBytes: 1_000_000 }),
    (err) => err instanceof AudioPreflightError && err.status === 503);
  await assert.rejects(() => decodeCanonicalAudio(new File(["not audio"], "fixture"), signal, command),
    (err) => err instanceof AudioPreflightError && err.status === 415);
});
