import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { beforeEach, test } from "node:test";

let dbImports = 0;
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "@/lib/db/client") {
      dbImports++;
      throw new Error("device talk must not load the private Brain database");
    }
    return nextResolve(specifier, context);
  },
});
const { POST } = await import("./route.ts");

const talkToken = "test-talk-credential";
const uploadToken = "test-record-only-credential";
const pcm = Uint8Array.of(0x34, 0x12, 0xfe, 0xff);

beforeEach(() => {
  process.env.ARCA_DEVICE_TALK_TOKEN = talkToken;
  process.env.ARCA_INGEST_TOKEN = uploadToken;
  process.env.ARCA_HARDWARE_MAIL_TO = "test-owner@example.invalid";
  process.env.ARCA_DEVICE_TALK_OWNER = "email:test-owner@example.invalid";
  process.env.OPENAI_API_KEY = "test-openai";
  process.env.ELEVENLABS_API_KEY = "test-tts";
  delete process.env.DATABASE_URL;
});

function wav() {
  const bytes = new Uint8Array(44 + 3_200);
  const view = new DataView(bytes.buffer);
  const tag = (offset: number, value: string) => bytes.set(new TextEncoder().encode(value), offset);
  tag(0, "RIFF");
  view.setUint32(4, bytes.length - 8, true);
  tag(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, 16_000, true);
  view.setUint32(28, 32_000, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  tag(36, "data");
  view.setUint32(40, bytes.length - 44, true);
  return bytes;
}

function post(body: BodyInit | ReadableStream<Uint8Array>, headers: Record<string, string> = {}, token = talkToken) {
  const init: RequestInit & { duplex: "half" } = {
    method: "POST", headers: { "x-arca-device-token": token, ...headers }, body, duplex: "half",
  };
  return new Request("http://arca.test/api/device/talk", init);
}

function providerMock(voice: string, transcript: string, tts: (part: number, signal?: AbortSignal | null) => Promise<Response>) {
  let part = 0;
  return async (url: RequestInfo | URL, init?: RequestInit) => {
    if (String(url) === "https://api.openai.com/v1/audio/transcriptions") {
      const file = (init?.body as FormData).get("file");
      assert.ok(file instanceof File);
      assert.equal(file.size, wav().length);
      return Response.json({ text: transcript });
    }
    if (String(url) === "https://api.openai.com/v1/chat/completions") {
      const request = JSON.parse(String(init?.body));
      assert.equal(request.messages[0].role, "system");
      assert.doesNotMatch(request.messages[0].content, /test-owner|기억/);
      return Response.json({ choices: [{ message: { content: voice } }] });
    }
    assert.match(String(url), /\/stream\?output_format=pcm_16000$/);
    return tts(++part, init?.signal);
  };
}

test("upload-only credential reaches neither the private Brain nor a provider", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => { throw new Error("unexpected provider call"); });
  const request = post(wav(), { "content-type": "audio/wav" }, uploadToken);
  assert.equal((await POST(request)).status, 401);
  assert.equal(request.bodyUsed, false);
  assert.equal(dbImports, 0);
  assert.equal(fetch.mock.callCount(), 0);
  process.env.ARCA_DEVICE_TALK_TOKEN = uploadToken;
  assert.equal((await POST(post(wav(), {}, uploadToken))).status, 503);
});

test("invalid or oversized audio is rejected before transcription", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => { throw new Error("unexpected provider call"); });
  const malformed = wav();
  malformed[0] = 0;
  assert.equal((await POST(post(malformed, { "content-type": "audio/wav" }))).status, 400);
  const declared = post(wav(), { "content-length": String(5 * 1024 * 1024) });
  assert.equal((await POST(declared)).status, 413);
  assert.equal(declared.bodyUsed, false);
  const stream = new ReadableStream({ start(controller) {
    for (let i = 0; i < 5; i++) controller.enqueue(new Uint8Array(1024 * 1024));
    controller.close();
  } });
  assert.equal((await POST(post(stream))).status, 413);
  assert.equal(fetch.mock.callCount(), 0);
});

test("PCM bytes are unmodified and long UTF-8 metadata remains decodable", async (t) => {
  const text = "x한😀".repeat(420);
  const reply = "x한".repeat(420);
  t.mock.method(globalThis, "fetch", providerMock(reply, text, async () => new Response(pcm)));
  const form = new FormData();
  form.set("audio", new File([wav()], "test.wav", { type: "audio/wav" }));
  const response = await POST(post(form));
  assert.equal(response.status, 200);
  assert.equal(dbImports, 0);
  assert.equal(response.headers.get("content-type"), "application/octet-stream");
  assert.deepEqual(new Uint8Array(await response.arrayBuffer()), pcm);
  for (const [name, full] of [["x-arca-transcript", text], ["x-arca-reply", reply]]) {
    const value = response.headers.get(name)!;
    const decoded = decodeURIComponent(value);
    assert.ok(value.length <= 3800 && decoded.length < full.length && full.startsWith(decoded));
  }
});

test("first PCM still plays when the second fetch rejects during synthesis", async (t) => {
  const first = new ReadableStream({ async pull(controller) {
    await new Promise<void>((resolve) => setImmediate(resolve));
    controller.enqueue(pcm);
    controller.close();
  } });
  t.mock.method(globalThis, "fetch", providerMock("첫 문장. 다음 문장.", "테스트", async (part) => {
    if (part === 2) throw new Error("synthetic TTS failure");
    return new Response(first);
  }));
  const response = await POST(post(wav(), { "content-type": "audio/wav" }));
  assert.equal(response.status, 200);
  assert.deepEqual(new Uint8Array(await response.arrayBuffer()), pcm);
});

test("cancelling playback aborts the upstream requests", async (t) => {
  let signal: AbortSignal | null | undefined;
  t.mock.method(globalThis, "fetch", providerMock("테스트 답변", "테스트", async (_, fetchSignal) => {
    signal = fetchSignal;
    return new Response(new ReadableStream<Uint8Array>({ start(controller) { controller.enqueue(pcm); } }));
  }));
  const response = await POST(post(wav(), { "content-type": "audio/wav" }));
  const reader = response.body!.getReader();
  assert.deepEqual((await reader.read()).value, pcm);
  await reader.cancel();
  assert.equal(signal?.aborted, true);
});
