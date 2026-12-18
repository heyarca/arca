import assert from "node:assert/strict";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { NextRequest } from "next/server";

import { getMemory } from "@/lib/secondbrain/store";
import { POST } from "./route.ts";

const url = "http://localhost/api/process-recording";

function upload(file: File) {
  const body = new FormData();
  body.set("recording", file);
  return POST(new NextRequest(url, { method: "POST", body }));
}

function note(text: string) {
  return POST(new NextRequest(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ text }),
  }));
}

test("dashboard saves recordings and typed notes, and rejects invalid input without saving", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "arca-recording-"));
  const previous = process.env;
  t.after(async () => {
    process.env = previous;
    await rm(dir, { recursive: true, force: true });
  });
  process.env = {
    NODE_ENV: "test",
    ARCA_DATA_DIR: dir,
    TRANSCRIPTION_PROVIDER: "demo",
    AUTO_PUSH_TARGETS: "none",
  };

  const recording = await upload(new File(["fixture"], "meeting.wav", { type: "audio/wav" }));
  assert.equal(recording.status, 200);
  const audio = await recording.json();
  assert.deepEqual(audio.tags, ["dashboard"]);
  assert.equal(audio.sourceFileName, "meeting.wav");
  assert.equal(audio.isDemo, true);
  assert.deepEqual(await getMemory(audio.id), audio);

  const typed = await note("  Test note  ");
  assert.equal(typed.status, 200);
  const text = await typed.json();
  assert.deepEqual(text.tags, ["dashboard", "text"]);
  assert.equal(text.transcript.segments[0].text, "Test note");
  assert.deepEqual(await getMemory(text.id), text);

  assert.equal((await note(" ")).status, 400);
  assert.equal((await upload(new File([], "empty.wav"))).status, 400);
  assert.equal((await upload(new File(["fixture"], "image.png", { type: "image/png" }))).status, 415);
  assert.deepEqual(
    (await readdir(join(dir, "memories"))).sort(),
    [`${audio.id}.json`, `${text.id}.json`].sort(),
  );
});
