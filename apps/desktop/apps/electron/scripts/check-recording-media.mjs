// Synthetic recording through the built private daemon and the production Electron proxy.
// Run from desktop/: node apps/electron/scripts/check-recording-media.mjs target/debug/arca-harnessd
import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdir, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { startHarnessProxy } from "../src/proxy.ts";

if (process.platform !== "darwin" || !process.argv[2]) {
  throw new Error("Pass a built macOS arca-harnessd binary");
}

const root = await mkdtemp(join(await realpath(tmpdir()), "arca-recording-media-"));
const bearer = randomBytes(32).toString("hex");
const id = "e81eae55-94e0-407f-802d-0dab14cd7655";
const sampleRate = 16000;
let child;
let proxy;
try {
  const meeting = join(root, "meetings", id);
  const session = join(root, "recordings", "owners", "desktop", "sessions", id);
  await mkdir(meeting, { mode: 0o700, recursive: true });
  await mkdir(session, { mode: 0o700, recursive: true });
  await writeFile(join(meeting, "meeting.json"), JSON.stringify({
    id, createdAt: 0, phase: "failed", choice: {}, notes: null, segments: [],
    transcriptionMs: 0, notesMs: 0, durationMs: 0,
  }));
  await writeFile(join(session, "session.json"), '{"formatVersion":1,"owner":"desktop"}');
  await writeFile(join(session, "microphone.caf"), capture(2000, sampleRate / 2));
  await writeFile(join(session, "systemAudio.caf"), capture(10000, sampleRate));
  await writeFile(join(session, "finished"), "arca-audio-v1\n");

  child = spawn(resolve(process.argv[2]), ["--desktop-chat", root, join(root, "no-engine"), "fixture"], {
    env: { PATH: process.env.PATH, HOME: root, TMPDIR: root, ARCA_LOG_DIR: root },
    stdio: ["pipe", "pipe", "inherit"],
  });
  child.stdin.end(bearer);
  const port = await awaitPort(child);
  proxy = await startHarnessProxy({ target: { host: "127.0.0.1", port }, bearer, recordingMedia: true });
  const route = `/v3/meetings/${id}/audio`;
  const denial = await fetch(`http://127.0.0.1:${port}${route}.wav`);
  assert.equal(denial.status, 401);
  const audioUrl = `${proxy.url}${route}.wav`;
  assert.equal((await fetch(audioUrl, { headers: { origin: "https://example.test" } })).status, 404);
  const headers = { origin: "null" };
  const metadata = await fetch(`${proxy.url}${route}`, { headers });
  assert.equal(metadata.status, 200);
  const audio = await metadata.json();
  assert.equal(audio.durationSeconds, 1);
  assert.deepEqual(audio.channelRangesSeconds, {
    mic: [{ start: 0, end: 0.5 }], system: [{ start: 0, end: 1 }],
  });
  assert(Math.abs(audio.peaks[0] - 6000 / 32768) < 1e-7);
  assert(Math.abs(audio.peaks.at(-1) - 10000 / 32768) < 1e-7);
  const span = await fetch(audioUrl, { headers: { ...headers, Range: "bytes=16042-16045" } });
  assert.equal(span.status, 206);
  assert.equal(span.headers.get("content-range"), "bytes 16042-16045/32044");
  assert.equal(span.headers.get("cache-control"), "private, no-store");
  const pcm = Buffer.from(await span.arrayBuffer());
  assert.equal(pcm.length, 4);
  assert.equal(pcm.readInt16LE(0), 6000);
  assert.equal(pcm.readInt16LE(2), 10000);
  console.log("PASS: private failed recording metadata, PCM mix and byte range through production proxy; unauthorized and remote-origin requests denied");
} finally {
  await proxy?.close();
  if (child?.pid && child.exitCode === null && child.signalCode === null) {
    const stopped = once(child, "exit");
    child.kill();
    await stopped;
  }
  await rm(root, { recursive: true, force: true });
}

function capture(value, frames) {
  const caf = Buffer.alloc(68 + frames * 2);
  caf.write("caff\0\x01\0\0desc", 0, "latin1");
  caf.writeBigUInt64BE(32n, 12);
  caf.writeDoubleBE(sampleRate, 20);
  caf.write("lpcm", 28);
  [2, 2, 1, 1, 16].forEach((value, i) => caf.writeUInt32BE(value, 32 + 4 * i));
  caf.write("data", 52);
  caf.writeBigInt64BE(-1n, 56);
  for (let i = 0; i < frames; i++) caf.writeInt16LE(value, 68 + i * 2);
  return caf;
}

async function awaitPort(child) {
  const lines = createInterface({ input: child.stdout });
  const stop = setTimeout(() => child.kill(), 10000);
  try {
    for await (const line of lines) {
      const match = /^listening (\d+)$/.exec(line);
      if (match) return Number(match[1]);
    }
    throw new Error("Private daemon did not start");
  } finally {
    clearTimeout(stop);
    lines.close();
  }
}
