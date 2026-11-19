/**
 * POST /api/device/talk — push-to-talk conversation for ARCA Core.
 *
 * Input: mono 16 kHz, 16-bit PCM WAV, raw or as the `audio` part of multipart.
 * Optional x-arca-history: URL-encoded JSON [{role,content}].
 * Output: raw signed little-endian 16-bit PCM, mono 16 kHz, streamed from TTS
 * (application/octet-stream). x-arca-transcript and x-arca-reply carry URL-encoded
 * UTF-8; x-arca-timing carries timings in ms. Returns 204 for no speech.
 *
 * ARCA_DEVICE_TALK_TOKEN authenticates x-arca-device-token or Bearer. It must
 * not be shared with the recorder upload routes. This endpoint has no user
 * identity and does not fetch or send a user's private Brain memory.
 */

import { timingSafeEqual } from "node:crypto";

import { cloudModel } from "@/lib/anthropic-compat";
import { elevenLabsKey, hardwareIngestToken, openAiKey } from "@/lib/config";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 60;

const MAX_AUDIO_BYTES = 4 * 1024 * 1024; // ~2 min at 32 KB/s; Vercel caps bodies at 4.5 MB
const MULTIPART_OVERHEAD_BYTES = 64 * 1024;
const MAX_HISTORY = 8;
const MAX_METADATA_BYTES = 3_800;
// Default: "JISOO" (Korean, female, warm) from this account's voice library; override per deployment.
const DEFAULT_VOICE = "iWLjl1zCuqXRkW6494ve";

const PERSONA_KO = [
  "너는 ARCA, 사용자의 컴패니언이야. 지금 사용자는 손바닥만 한 ARCA Core 기기를 들고 버튼을 눌러 음성으로 말하고 있어.",
  "답은 소리로 재생돼. 한국어로, 한두 문장으로 짧고 따뜻하게 답해. 말투는 꼭 해요체(\"확인해 봐요\", \"챙겨요\")로 하고, 합니다체(\"~입니다\", \"~하세요\")나 반말은 쓰지 마. 목록, 마크다운, 이모지, URL은 쓰지 마. 같은 말을 두 번 반복하지 마.",
  "부탁받은 할 일이나 결정은 또렷하게 한 문장으로 다시 말해줘. 모르면 지어내지 말고 모른다고 해.",
  "사용자가 영어로 말하면 영어로 답해.",
].join("\n");

export async function POST(request: Request) {
  const t0 = Date.now();

  const required = process.env.ARCA_DEVICE_TALK_TOKEN?.trim();
  if (!required || required === hardwareIngestToken()) {
    // Fail closed: this route spends on three providers.
    return Response.json({ error: "Device talk is not configured." }, { status: 503 });
  }
  const authorization = request.headers.get("authorization");
  const provided = request.headers.get("x-arca-device-token") ?? /^Bearer (.+)$/i.exec(authorization ?? "")?.[1] ?? "";
  const expected = Buffer.from(required);
  const received = Buffer.from(provided);
  if (received.length !== expected.length || !timingSafeEqual(received, expected)) {
    return Response.json({ error: "Invalid ARCA hardware token." }, { status: 401 });
  }

  const oa = openAiKey();
  const el = elevenLabsKey();
  if (!oa || !el) {
    return Response.json({ error: "Speech providers are not configured." }, { status: 503 });
  }

  const audio = await readAudio(request);
  if ("error" in audio) return Response.json({ error: audio.error }, { status: audio.status });

  // ---- STT -----------------------------------------------------------------
  const sttForm = new FormData();
  sttForm.set("file", new File([audio.bytes], "turn.wav", { type: "audio/wav" }));
  sttForm.set("model", process.env.ARCA_TRANSCRIBE_MODEL?.trim() || "whisper-1");
  sttForm.set("temperature", "0");
  const lang = request.headers.get("x-arca-language")?.trim();
  if (lang && lang !== "auto") sttForm.set("language", lang);
  let transcript: string;
  try {
    const stt = await fetch("https://api.openai.com/v1/audio/transcriptions", {
      method: "POST",
      headers: { Authorization: `Bearer ${oa}` },
      body: sttForm,
      signal: request.signal,
    });
    if (!stt.ok) {
      await stt.body?.cancel();
      throw new Error(`STT status ${stt.status}`);
    }
    const { text } = (await stt.json()) as { text?: unknown };
    if (typeof text !== "string") throw new Error("Invalid STT response");
    transcript = text.trim();
  } catch {
    return Response.json({ error: "Transcription failed." }, { status: 502 });
  }
  const tStt = Date.now();
  if (!isSpeech(transcript)) {
    return new Response(null, {
      status: 204,
      headers: { "x-arca-transcript": enc(transcript), "x-arca-timing": `stt=${tStt - t0}` },
    });
  }

  // ---- agent ---------------------------------------------------------------
  const now = new Date().toLocaleString("ko-KR", { timeZone: "Asia/Seoul", dateStyle: "full", timeStyle: "short" });
  const system = `${PERSONA_KO}\n\n지금: ${now} (KST)`;
  const messages = [...parseHistory(request.headers.get("x-arca-history")), { role: "user" as const, content: transcript }];

  let reply = "";
  try {
    // Straight to OpenAI (same key + model family as the compat client) so a
    // voice turn can skip reasoning: it measured ~1.9 s vs ~5 s with it.
    const res = await fetch("https://api.openai.com/v1/chat/completions", {
      method: "POST",
      headers: { authorization: `Bearer ${oa}`, "content-type": "application/json" },
      signal: request.signal,
      body: JSON.stringify({
        model: process.env.ARCA_DEVICE_TALK_MODEL?.trim() || cloudModel(),
        reasoning_effort: "none",
        max_completion_tokens: 400,
        messages: [{ role: "system", content: system }, ...messages],
      }),
    });
    if (!res.ok) {
      await res.body?.cancel();
      throw new Error(`OpenAI status ${res.status}`);
    }
    const body = (await res.json()) as { choices?: { message?: { content?: string } }[] };
    reply = speakable(body.choices?.[0]?.message?.content ?? "");
  } catch {
    return Response.json({ error: "ARCA could not answer." }, { status: 502 });
  }
  if (!reply) reply = "잘 못 들었어요. 한 번만 다시 말해 줄래요?";
  const tAgent = Date.now();

  // ---- TTS, one sentence at a time -------------------------------------------
  // The first sentence is synthesized alone so the device hears ARCA as soon as
  // that one short clip is ready; the rest follows on the same response body.
  const voice = process.env.ARCA_DEVICE_VOICE_ID?.trim() || DEFAULT_VOICE;
  const model = process.env.ARCA_DEVICE_TTS_MODEL?.trim() || "eleven_flash_v2_5";
  const parts = sentences(reply);
  const upstream = new AbortController();
  const signal = AbortSignal.any([request.signal, upstream.signal]);
  const tts = (text: string) =>
    fetch(`https://api.elevenlabs.io/v1/text-to-speech/${encodeURIComponent(voice)}/stream?output_format=pcm_16000`, {
      method: "POST",
      headers: { "xi-api-key": el, "content-type": "application/json", accept: "audio/pcm" },
      body: JSON.stringify({ text, model_id: model }),
      signal,
    }).then(async (response) => {
      if (response.ok && response.body) return response.body;
      await response.body?.cancel();
      return null;
    }).catch(() => null);

  const first = await tts(parts[0]);
  if (!first) return Response.json({ error: "Voice failed." }, { status: 502 });
  const tFirst = Date.now();
  // Start the second clip now. Its failure is handled immediately by tts().
  let rest = parts.length > 1 ? tts(parts.slice(1).join(" ")) : null;
  let reader: ReadableStreamDefaultReader<Uint8Array> | undefined = first.getReader();
  let cancelled = false;
  const body = new ReadableStream<Uint8Array>({
    async pull(controller) {
      try {
        while (reader) {
          const chunk = await reader.read();
          if (cancelled) return;
          if (!chunk.done) {
            controller.enqueue(chunk.value);
            return;
          }
          reader.releaseLock();
          reader = undefined;
          if (rest) {
            const pending = rest;
            rest = null;
            const stream = await pending;
            if (cancelled) return;
            reader = stream?.getReader();
          }
        }
        controller.close();
      } catch (error) {
        upstream.abort();
        reader?.releaseLock();
        reader = undefined;
        controller.error(error);
      }
    },
    async cancel() {
      cancelled = true;
      upstream.abort();
      const active = reader;
      reader = undefined;
      await active?.cancel().catch(() => {});
      active?.releaseLock();
    },
  });

  return new Response(body, {
    status: 200,
    headers: {
      "content-type": "application/octet-stream",
      "cache-control": "no-store",
      "x-arca-transcript": enc(transcript),
      "x-arca-reply": enc(reply),
      "x-arca-timing": `stt=${tStt - t0};agent=${tAgent - tStt};tts_first=${tFirst - tAgent};total_to_audio=${tFirst - t0}`,
    },
  });
}

/** Strip what a voice cannot say: markdown, emoji, bracketed tool tags. */
function speakable(text: string): string {
  return text
    .replace(/\[[A-Z]+:[^\]]*\]/g, "")
    .replace(/[*_`#>]+/g, "")
    .replace(/\p{Extended_Pictographic}/gu, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** Sentence split that keeps the first clip short; never returns an empty list. */
function sentences(text: string): string[] {
  const out = text.match(/[^.!?。？！]+[.!?。？！]*/g)?.map((s) => s.trim()).filter(Boolean) ?? [];
  return out.length ? out : [text];
}

async function readAudio(
  request: Request,
): Promise<{ bytes: ArrayBuffer } | { error: string; status: number }> {
  const type = request.headers.get("content-type") ?? "";
  const multipart = /^multipart\/form-data(?:;|$)/i.test(type);
  const limit = MAX_AUDIO_BYTES + (multipart ? MULTIPART_OVERHEAD_BYTES : 0);
  const tooLarge = { error: "Audio is over 4 MiB; keep a turn under 2 minutes.", status: 413 };
  const length = request.headers.get("content-length");
  if (length !== null && !/^\d+$/.test(length)) return { error: "Invalid Content-Length.", status: 400 };
  if (length !== null && Number(length) > limit) return tooLarge;
  if (!request.body) return { error: "Audio is required.", status: 400 };

  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > limit) {
        void reader.cancel().catch(() => {});
        return tooLarge;
      }
      chunks.push(value);
    }
  } catch {
    return { error: "Could not read the audio body.", status: 400 };
  } finally {
    reader.releaseLock();
  }

  const joined = new Uint8Array(size);
  let at = 0;
  for (const chunk of chunks) {
    joined.set(chunk, at);
    at += chunk.byteLength;
  }
  let bytes = joined.buffer;
  if (multipart) {
    const form = await new Response(bytes, { headers: { "content-type": type } }).formData().catch(() => null);
    const file = form?.get("audio") ?? form?.get("recording");
    if (!(file instanceof File)) return { error: "An `audio` part is required.", status: 400 };
    if (file.size > MAX_AUDIO_BYTES) return tooLarge;
    bytes = await file.arrayBuffer();
  }
  if (!validWav(bytes)) return { error: "Expected at least 0.1 seconds of mono 16 kHz 16-bit PCM WAV.", status: 400 };
  return { bytes };
}

function validWav(bytes: ArrayBuffer): boolean {
  if (bytes.byteLength < 44 + 3_200) return false;
  const view = new DataView(bytes);
  // Chunk names are ASCII fourCCs; offsets and lengths are little-endian.
  if (view.getUint32(0) !== 0x52494646 || view.getUint32(8) !== 0x57415645) return false; // RIFF/WAVE
  const end = view.getUint32(4, true) + 8;
  if (end !== bytes.byteLength) return false;
  let format = false;
  let audio = false;
  let at = 12;
  while (at + 8 <= end) {
    const kind = view.getUint32(at);
    const size = view.getUint32(at + 4, true);
    const data = at + 8;
    at = data + size + (size % 2);
    if (at > end) return false;
    if (kind === 0x666d7420) { // fmt
      if (format || size < 16 || view.getUint16(data, true) !== 1 || view.getUint16(data + 2, true) !== 1 ||
          view.getUint32(data + 4, true) !== 16_000 || view.getUint32(data + 8, true) !== 32_000 ||
          view.getUint16(data + 12, true) !== 2 || view.getUint16(data + 14, true) !== 16) return false;
      format = true;
    } else if (kind === 0x64617461) { // data
      if (audio || !format || size < 3_200 || size % 2 !== 0) return false;
      audio = true;
    }
  }
  return audio && at === end;
}

/** Whisper's well-known silence hallucinations are not a question. */
function isSpeech(text: string): boolean {
  const t = text.replace(/[\s.,!?…]/g, "");
  if (t.length < 2) return false;
  return !/^(시청해주셔서감사합니다|감사합니다|구독과좋아요|MBC뉴스|Thankyou(forwatching)?|you)$/i.test(t);
}

function parseHistory(raw: string | null): { role: "user" | "assistant"; content: string }[] {
  if (!raw) return [];
  try {
    const items = JSON.parse(decodeURIComponent(raw)) as unknown;
    if (!Array.isArray(items)) return [];
    const out = items
      .filter(
        (m): m is { role: "user" | "assistant"; content: string } =>
          !!m && (m.role === "user" || m.role === "assistant") && typeof m.content === "string" && m.content.trim() !== "",
      )
      .slice(-MAX_HISTORY)
      .map((m) => ({ role: m.role, content: m.content.slice(0, 600) }));
    while (out.length && out[0].role !== "user") out.shift();
    return out;
  } catch {
    return [];
  }
}

function enc(text: string): string {
  // for..of keeps pairs together; replace a lone surrogate from upstream JSON.
  let value = "";
  for (const character of text) {
    const encoded = encodeURIComponent(character.replace(/[\uD800-\uDFFF]/u, "\uFFFD"));
    if (value.length + encoded.length > MAX_METADATA_BYTES) break;
    value += encoded;
  }
  return value;
}
