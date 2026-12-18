import { execFile } from "node:child_process";
import { renameSync } from "node:fs";
import { mkdtemp, open, rm, type FileHandle } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { promisify } from "node:util";

const exec = promisify(execFile);
const MAX_WAV_BYTES = 128 * 1024 * 1024;
const CHUNK_BYTES = 64 * 1024;
const RATE = 16_000;
const HEADER_BYTES = 44;
const PCM_SUBFORMAT = Buffer.from("0100000000001000800000aa00389b71", "hex");
const CHANNELS = new Set(["microphone", "systemAudio", "mixed"]);

type Track = { file: FileHandle; start: number; bytes: number };

function unsupported(): never {
  throw new Error("Swift archive audio is unreadable or unsupported");
}

function oversized(): never {
  throw new Error("Swift archive audio exceeds the 128 MiB playback limit");
}

async function needsDownmix(input: string): Promise<boolean> {
  try {
    const { stdout } = await exec("/usr/bin/afinfo", ["-x", input]);
    const tracks = [...stdout.matchAll(/<track\b[^>]*>([\s\S]*?)<\/track>/g)];
    const channels = tracks[0]?.[1]?.match(/<num_channels>([1-9]\d*)<\/num_channels>/)?.[1];
    if (tracks.length === 1 && channels) return channels !== "1";
  } catch {
    // The decoder's errors can include local paths.
  }
  return unsupported();
}

async function convert(input: string, output: string, assertCurrent: () => void): Promise<void> {
  assertCurrent();
  const source = resolve(input);
  const downmix = await needsDownmix(source);
  assertCurrent();
  try {
    // macOS Bash uses 1 KiB units for ulimit -f. Cap writes in the child,
    // rather than discovering an oversized file after decoding it.
    await exec("/bin/bash", ["-p", "-c",
      'ulimit -c 0 && ulimit -f "$1" && shift && umask 077 && exec /usr/bin/afconvert "$@"',
      "afconvert", String(MAX_WAV_BYTES / 1024),
      "--no-filler", "-f", "WAVE", "-d", `LEI16@${RATE}`, "-c", "1",
      ...(downmix ? ["--mix"] : []), source, output,
    ]);
  } catch (error) {
    if (error && typeof error === "object" && "signal" in error && error.signal === "SIGXFSZ") oversized();
    unsupported();
  }
  assertCurrent();
}

async function readExact(file: FileHandle, buffer: Buffer, length: number, position: number): Promise<void> {
  let read = 0;
  while (read < length) {
    const { bytesRead } = await file.read(buffer, read, length - read, position + read);
    if (!bytesRead) unsupported();
    read += bytesRead;
  }
}

async function readTrack(file: FileHandle): Promise<Track> {
  const { size } = await file.stat();
  if (size > MAX_WAV_BYTES) oversized();
  const header = Buffer.alloc(40);
  await readExact(file, header, 12, 0);
  if (header.toString("ascii", 0, 4) !== "RIFF" || header.toString("ascii", 8, 12) !== "WAVE" ||
      header.readUInt32LE(4) + 8 !== size) unsupported();
  let pcm = false;
  for (let offset = 12; offset + 8 <= size;) {
    await readExact(file, header, 8, offset);
    const type = header.toString("ascii", 0, 4);
    const bytes = header.readUInt32LE(4);
    const start = offset + 8;
    offset = start + bytes + (bytes % 2);
    if (offset > size) unsupported();
    if (type === "fmt ") {
      if (pcm || bytes < 16) unsupported();
      await readExact(file, header, Math.min(bytes, header.length), start);
      const format = header.readUInt16LE(0);
      // Core Audio uses an extensible PCM header for sources with a channel layout.
      pcm = format === 1 || (format === 0xfffe && bytes >= 40 && header.readUInt16LE(16) >= 22 &&
        header.readUInt16LE(18) === 16 && header.subarray(24, 40).equals(PCM_SUBFORMAT));
      if (!pcm || header.readUInt16LE(2) !== 1 || header.readUInt32LE(4) !== RATE ||
          header.readUInt32LE(8) !== RATE * 2 || header.readUInt16LE(12) !== 2 ||
          header.readUInt16LE(14) !== 16) unsupported();
    } else if (type === "data") {
      if (!pcm || !bytes || bytes % 2) unsupported();
      return { file, start, bytes };
    }
  }
  return unsupported();
}

async function writeExact(file: FileHandle, buffer: Buffer, length: number, position: number): Promise<void> {
  let written = 0;
  while (written < length) {
    const { bytesWritten } = await file.write(buffer, written, length - written, position + written);
    if (!bytesWritten) throw new Error("Could not write the Swift archive audio mix");
    written += bytesWritten;
  }
}

function playbackHeader(bytes: number): Buffer {
  const header = Buffer.alloc(HEADER_BYTES);
  header.write("RIFF", 0);
  header.writeUInt32LE(bytes + 36, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(RATE, 24);
  header.writeUInt32LE(RATE * 2, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(bytes, 40);
  return header;
}

async function writePlayback(longer: Track, shorter: Track | undefined, assertCurrent: () => void): Promise<void> {
  const left = Buffer.alloc(CHUNK_BYTES);
  const right = Buffer.alloc(CHUNK_BYTES);
  // Move data left in place if the native WAV has extra header bytes. Otherwise
  // only touch the samples that need mixing.
  const end = longer.start === HEADER_BYTES ? (shorter?.bytes ?? 0) : longer.bytes;
  for (let offset = 0; offset < end; offset += CHUNK_BYTES) {
    assertCurrent();
    const count = Math.min(CHUNK_BYTES, end - offset);
    await readExact(longer.file, left, count, longer.start + offset);
    if (shorter && offset < shorter.bytes) {
      const overlap = Math.min(count, shorter.bytes - offset);
      await readExact(shorter.file, right, overlap, shorter.start + offset);
      // Match native playback: average overlapping samples and keep the longer tail.
      for (let i = 0; i < overlap; i += 2) {
        left.writeInt16LE(Math.trunc((left.readInt16LE(i) + right.readInt16LE(i)) / 2), i);
      }
    }
    await writeExact(longer.file, left, count, HEADER_BYTES + offset);
  }
  assertCurrent();
  // arca-audio's import parser requires PCM format tag 1, not extensible PCM.
  await writeExact(longer.file, playbackHeader(longer.bytes), HEADER_BYTES, 0);
  await longer.file.truncate(HEADER_BYTES + longer.bytes);
}

async function preparePlayback(a: string, b: string | undefined, assertCurrent: () => void): Promise<string> {
  const first = await open(a, "r+");
  let second: FileHandle | undefined;
  try {
    const firstTrack = await readTrack(first);
    second = b ? await open(b, "r+") : undefined;
    const secondTrack = second ? await readTrack(second) : undefined;
    if (b && secondTrack && secondTrack.bytes > firstTrack.bytes) {
      await writePlayback(secondTrack, firstTrack, assertCurrent);
      return b;
    }
    await writePlayback(firstTrack, secondTrack, assertCurrent);
    return a;
  } finally {
    await Promise.all([first.close(), second?.close()]);
  }
}

export async function normalizeSwiftAudio(
  inputs: readonly { channel: string; path: string }[],
  output: string,
  assertCurrent: () => void,
): Promise<void> {
  const [first, second] = inputs;
  if (!first || inputs.length > 2 || (second && first.channel === second.channel)) {
    throw new Error("Swift archive audio has an ambiguous track layout");
  }
  if (inputs.some(({ channel }) => !CHANNELS.has(channel))) unsupported();
  const mixed = inputs.find(({ channel }) => channel === "mixed");

  assertCurrent();
  const destination = resolve(output);
  const scratch = await mkdtemp(join(dirname(destination), ".normalize-"));
  try {
    const a = join(scratch, "first.wav");
    await convert((mixed ?? first).path, a, assertCurrent);
    let b: string | undefined;
    if (second && !mixed) {
      b = join(scratch, "second.wav");
      await convert(second.path, b, assertCurrent);
    }
    const result = await preparePlayback(a, b, assertCurrent);
    assertCurrent();
    renameSync(result, destination);
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}
