import { execFile } from "node:child_process";
import { mkdtemp, readFile, readdir, rm, truncate, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { normalizeSwiftAudio } from "./swiftArchiveAudio";

const exec = promisify(execFile);
const active = () => undefined;

function waveHeader(size: number, rate: number, channels: number): Buffer {
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(size + 36, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(channels, 22);
  header.writeUInt32LE(rate, 24);
  header.writeUInt32LE(rate * channels * 2, 28);
  header.writeUInt16LE(channels * 2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(size, 40);
  return header;
}

async function writeWave(path: string, samples: number[], rate = 16_000, channels = 1): Promise<Buffer> {
  const pcm = Buffer.alloc(samples.length * 2);
  samples.forEach((sample, i) => pcm.writeInt16LE(sample, i * 2));
  const wave = Buffer.concat([waveHeader(pcm.length, rate, channels), pcm]);
  await writeFile(path, wave);
  return wave;
}

async function writeM4a(directory: string, name: string, samples: number[]): Promise<string> {
  const seed = join(directory, `${name}-seed.wav`);
  const path = join(directory, `${name}.m4a`);
  await writeWave(seed, samples);
  await exec("/usr/bin/afconvert", ["-f", "m4af", "-d", "aac@16000", "-b", "32000", seed, path]);
  return path;
}

async function readNormalizedWave(path: string): Promise<Buffer> {
  const wave = await readFile(path);
  const pcm = wave.subarray(44);
  expect(wave.subarray(0, 44)).toEqual(waveHeader(pcm.length, 16_000, 1));
  return pcm;
}

describe("Swift archive audio track selection", () => {
  it.each([
    { layout: "duplicate channels", channels: ["microphone", "microphone"] },
    { layout: "more than two tracks", channels: ["microphone", "mixed", "systemAudio"] },
  ])("rejects $layout", async ({ channels }) => {
    const inputs = channels.map(channel => ({ channel, path: "/not-used.wav" }));
    await expect(normalizeSwiftAudio(inputs, "/not-used.wav", active)).rejects.toThrow(/ambiguous track layout/i);
  });
});

describe.skipIf(process.platform !== "darwin")("Swift archive audio conversion", () => {
  let directory: string;
  let output: string;

  beforeEach(async () => {
    directory = await mkdtemp(join(tmpdir(), "arca-swift-audio-"));
    output = join(directory, "import.wav");
  });
  afterEach(async () => { await rm(directory, { recursive: true, force: true }); });

  it("resamples stereo CAF to mono WAV without dropping either side", async () => {
    const stereo = join(directory, "stereo.wav");
    const caf = join(directory, "system.caf");
    const frames = 4_800;
    await writeWave(stereo, Array.from({ length: frames * 2 }, (_, i) =>
      i < frames ? (i % 2 ? 18_000 : 0) : (i % 2 ? 0 : -22_000)), 48_000, 2);
    await exec("/usr/bin/afconvert", ["-f", "caff", "-d", "LEF32@48000", "-l", "Stereo", stereo, caf]);
    const original = await readFile(caf);

    await normalizeSwiftAudio([{ channel: "systemAudio", path: caf }], output, active);

    const pcm = await readNormalizedWave(output);
    expect(pcm.length).toBe(1_600 * 2);
    expect(pcm.readInt16LE(400 * 2)).toBeGreaterThan(6_000);
    expect(pcm.readInt16LE(1_200 * 2)).toBeLessThan(-6_000);
    expect(await readFile(caf)).toEqual(original);
    expect((await readdir(directory)).sort()).toEqual(["import.wav", "stereo.wav", "system.caf"]);
  });

  it("mixes two aligned mono M4As across chunks and keeps the longer audio", async () => {
    const synth = (length: number, period: number, amplitude: number) =>
      Array.from({ length }, (_, i) => Math.round(amplitude * Math.sin(2 * Math.PI * i / period)));
    const [mic, system] = await Promise.all([
      writeM4a(directory, "mic", synth(33_001, 40, 12_000)),
      writeM4a(directory, "system", synth(40_000, 64, 15_000)),
    ]);
    const micTrack = { channel: "microphone", path: mic };
    const systemTrack = { channel: "systemAudio", path: system };
    const [originalMic, originalSystem] = await Promise.all([readFile(mic), readFile(system)]);
    const micWav = join(directory, "mic-only.wav");
    const systemWav = join(directory, "system-only.wav");
    await Promise.all([
      normalizeSwiftAudio([micTrack], micWav, active),
      normalizeSwiftAudio([systemTrack], systemWav, active),
    ]);

    await normalizeSwiftAudio([micTrack, systemTrack], output, active);

    const [pcm, micPcm, systemPcm] = await Promise.all([
      readNormalizedWave(output), readNormalizedWave(micWav), readNormalizedWave(systemWav),
    ]);
    expect(micPcm.length).toBe(33_001 * 2);
    expect(pcm.length).toBe(40_000 * 2);
    // afconvert can round a sample by one from run to run: its result changes with the length of its
    // arguments and environment. The mix and the single tracks are separate runs, so allow for that step.
    const off = (frame: number, expected: number) => Math.abs(pcm.readInt16LE(frame * 2) - expected);
    for (const frame of [1, 10, 32_767, 32_768, 33_000]) {
      const offset = frame * 2;
      const mean = Math.trunc((micPcm.readInt16LE(offset) + systemPcm.readInt16LE(offset)) / 2);
      expect(off(frame, mean)).toBeLessThanOrEqual(1);
    }
    const tail = Array.from({ length: 40_000 - 33_001 }, (_, i) => 33_001 + i);
    expect(Math.max(...tail.map(frame => off(frame, systemPcm.readInt16LE(frame * 2))))).toBeLessThanOrEqual(1);
    expect(await readFile(mic)).toEqual(originalMic);
    expect(await readFile(system)).toEqual(originalSystem);
  });

  it("uses the explicit mixed M4A instead of combining it with a split track", async () => {
    const mic = join(directory, "mic.wav");
    await writeWave(mic, Array<number>(16_000).fill(25_000));
    const mixed = await writeM4a(directory, "mixed",
      Array.from({ length: 16_000 }, (_, i) => Math.round(12_000 * Math.sin(i * Math.PI / 20))));

    await normalizeSwiftAudio([{ channel: "microphone", path: mic }, { channel: "mixed", path: mixed }], output, active);

    const pcm = await readNormalizedWave(output);
    expect(pcm.readInt16LE(8_030 * 2)).toBeLessThan(-5_000);
  });

  it("does not leave a result when a selected recording cannot be decoded", async () => {
    const mic = join(directory, "mic.wav");
    const broken = join(directory, "broken.caf");
    await writeWave(mic, [1_000, -1_000]);
    await writeFile(broken, "not audio");

    await expect(normalizeSwiftAudio([
      { channel: "microphone", path: mic }, { channel: "systemAudio", path: broken },
    ], output, active)).rejects.toThrow(/unreadable or unsupported/i);
    expect((await readdir(directory)).sort()).toEqual(["broken.caf", "mic.wav"]);
  });

  it("rejects audio that would exceed the playback size cap", async () => {
    const source = join(directory, "large.wav");
    const payloadBytes = 128 * 1024 * 1024;
    const header = waveHeader(payloadBytes, 16_000, 1);
    await writeFile(source, header);
    await truncate(source, payloadBytes + header.length);

    await expect(normalizeSwiftAudio([{ channel: "microphone", path: source }], output, active))
      .rejects.toThrow(/playback limit/i);
    expect(await readdir(directory)).toEqual(["large.wav"]);
  });

  it("removes its temporary files if the profile lease stops being current", async () => {
    const source = join(directory, "source.wav");
    await writeWave(source, [1_000, -1_000]);
    const stale = new Error("Profile changed");
    let current = true;

    await expect(normalizeSwiftAudio([{ channel: "microphone", path: source }], output, () => {
      if (!current) throw stale;
      current = false;
    })).rejects.toBe(stale);
    expect(await readdir(directory)).toEqual(["source.wav"]);
  });
});
