/**
 * POST /api/device/talk — push-to-talk conversation for ARCA Core.
 *
 * The device sends one spoken turn; it gets ARCA's spoken answer back.
 *
 *   in   body = WAV (16 kHz mono 16-bit is what the device records), either raw
 *        (`content-type: audio/wav`) or as the `audio` part of multipart.
 *        Optional `x-arca-history`: URL-encoded JSON [{role,content}] of the
 *        last few turns, so a follow-up question has context.
 *   out  200, body = raw PCM s16le 16 kHz mono (`content-type: audio/L16;
 *        rate=16000; channels=1`), streamed straight from TTS so the device
 *        can start playing before the whole reply exists.
 *        Headers (URL-encoded UTF-8): x-arca-transcript, x-arca-reply,
 *        x-arca-timing (stt/agent ms).
 *   204  nothing intelligible was said (no TTS spent).
 *
 * Auth: the hardware token the device already holds for uploads
 * (ARCA_INGEST_TOKEN via x-arca-device-token or Bearer). No provider key ever
 * reaches the device.
 *
 * Providers are the ones already configured for this project: OpenAI whisper-1
 * for STT (same as /api/arca/transcribe), the OpenAI-backed compat client for
 * the agent (same as /api/arca/chat), ElevenLabs for the voice.
 *
 * Memory: the hardware token names no person, so whose ARCA Brain grounds the
 * answer comes from ARCA_DEVICE_TALK_OWNER (an owner string like
 * "user:<id>" / "email:<addr>"), else the hardware owner's mail address
 * (ARCA_HARDWARE_MAIL_TO). Read-only: this route never writes memory.
 */

import { and, desc, eq, isNull } from "drizzle-orm";
import { NextRequest, NextResponse } from "next/server";

import { cloudModel } from "@/lib/anthropic-compat";
import { elevenLabsKey, hardwareIngestToken, openAiKey } from "@/lib/config";
import { db } from "@/lib/db/client";
import { memoryEntries, memoryPages, memoryViews } from "@/lib/db/schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 60;

const MAX_AUDIO_BYTES = 4 * 1024 * 1024; // ~2 min at 32 KB/s; Vercel caps bodies at 4.5 MB
const MAX_HISTORY = 8;
// Default: "JISOO" (Korean, female, warm) from this account's voice library; override per deployment.
const DEFAULT_VOICE = "iWLjl1zCuqXRkW6494ve";

const PERSONA_KO = [
  "너는 ARCA, 사용자의 컴패니언이야. 지금 사용자는 손바닥만 한 ARCA Core 기기를 들고 버튼을 눌러 음성으로 말하고 있어.",
  "답은 소리로 재생돼. 한국어로, 한두 문장으로 짧고 따뜻하게 답해. 말투는 꼭 해요체(\"확인해 봐요\", \"챙겨요\")로 하고, 합니다체(\"~입니다\", \"~하세요\")나 반말은 쓰지 마. 목록, 마크다운, 이모지, URL은 쓰지 마. 같은 말을 두 번 반복하지 마.",
  "부탁받은 할 일이나 결정은 또렷하게 한 문장으로 다시 말해줘. 모르면 지어내지 말고 모른다고 해.",
  "사용자가 영어로 말하면 영어로 답해.",
].join("\n");

export async function POST(request: NextRequest) {
  const t0 = Date.now();

  const required = hardwareIngestToken();
  if (!required) {
    // Fail closed: this route spends on three providers.
    return NextResponse.json({ error: "Device talk is not configured." }, { status: 503 });
  }
  const provided =
    request.headers.get("x-arca-device-token") ??
    request.headers.get("authorization")?.replace(/^Bearer\s+/i, "");
  if (provided !== required) {
    return NextResponse.json({ error: "Invalid ARCA hardware token." }, { status: 401 });
  }

  const oa = openAiKey();
  const el = elevenLabsKey();
  if (!oa || !el) {
    return NextResponse.json({ error: "Speech providers are not configured." }, { status: 503 });
  }

  const audio = await readAudio(request);
  if ("error" in audio) return NextResponse.json({ error: audio.error }, { status: audio.status });

  // ---- STT -----------------------------------------------------------------
  const sttForm = new FormData();
  sttForm.set("file", new File([audio.bytes], "turn.wav", { type: "audio/wav" }));
  sttForm.set("model", process.env.ARCA_TRANSCRIBE_MODEL?.trim() || "whisper-1");
  sttForm.set("temperature", "0");
  const lang = request.headers.get("x-arca-language")?.trim();
  if (lang && lang !== "auto") sttForm.set("language", lang);
  const stt = await fetch("https://api.openai.com/v1/audio/transcriptions", {
    method: "POST",
    headers: { Authorization: `Bearer ${oa}` },
    body: sttForm,
  });
  if (!stt.ok) {
    const detail = (await stt.text()).slice(0, 200);
    return NextResponse.json({ error: "Transcription failed.", detail }, { status: 502 });
  }
  const transcript = String(((await stt.json()) as { text?: string }).text ?? "").trim();
  const tStt = Date.now();
  if (!isSpeech(transcript)) {
    return new NextResponse(null, {
      status: 204,
      headers: { "x-arca-transcript": enc(transcript), "x-arca-timing": `stt=${tStt - t0}` },
    });
  }

  // ---- agent ---------------------------------------------------------------
  const memory = await brainBlock().catch(() => "");
  const now = new Date().toLocaleString("ko-KR", { timeZone: "Asia/Seoul", dateStyle: "full", timeStyle: "short" });
  const system = `${PERSONA_KO}\n\n지금: ${now} (KST)${memory}`;
  const messages = [...parseHistory(request.headers.get("x-arca-history")), { role: "user" as const, content: transcript }];

  let reply = "";
  try {
    // Straight to OpenAI (same key + model family as the compat client) so a
    // voice turn can skip reasoning: it measured ~1.9 s vs ~5 s with it.
    const res = await fetch("https://api.openai.com/v1/chat/completions", {
      method: "POST",
      headers: { authorization: `Bearer ${oa}`, "content-type": "application/json" },
      body: JSON.stringify({
        model: process.env.ARCA_DEVICE_TALK_MODEL?.trim() || cloudModel(),
        reasoning_effort: "none",
        max_completion_tokens: 400,
        messages: [{ role: "system", content: system }, ...messages],
      }),
    });
    if (!res.ok) throw new Error(`OpenAI ${res.status}: ${(await res.text()).slice(0, 200)}`);
    const body = (await res.json()) as { choices?: { message?: { content?: string } }[] };
    reply = speakable(body.choices?.[0]?.message?.content ?? "");
  } catch (err) {
    const detail = err instanceof Error ? err.message.slice(0, 200) : "agent error";
    console.error("[device-talk] agent", detail);
    return NextResponse.json({ error: "ARCA could not answer.", detail, transcript }, { status: 502 });
  }
  if (!reply) reply = "잘 못 들었어요. 한 번만 다시 말해 줄래요?";
  const tAgent = Date.now();

  // ---- TTS, one sentence at a time -------------------------------------------
  // The first sentence is synthesized alone so the device hears ARCA as soon as
  // that one short clip is ready; the rest follows on the same response body.
  const voice = process.env.ARCA_DEVICE_VOICE_ID?.trim() || DEFAULT_VOICE;
  const model = process.env.ARCA_DEVICE_TTS_MODEL?.trim() || "eleven_flash_v2_5";
  const parts = sentences(reply);
  const tts = (text: string) =>
    fetch(`https://api.elevenlabs.io/v1/text-to-speech/${encodeURIComponent(voice)}/stream?output_format=pcm_16000`, {
      method: "POST",
      headers: { "xi-api-key": el, "content-type": "application/json", accept: "audio/pcm" },
      body: JSON.stringify({ text, model_id: model }),
    });

  const first = await tts(parts[0]);
  if (!first.ok || !first.body) {
    const detail = (await first.text().catch(() => "")).slice(0, 200);
    console.error("[device-talk] tts", first.status, detail);
    return NextResponse.json({ error: "Voice failed.", detail, transcript, reply }, { status: 502 });
  }
  const tFirst = Date.now();
  // Kick the rest off now so it is synthesizing while the first part plays.
  const restReq = parts.length > 1 ? tts(parts.slice(1).join(" ")) : null;

  const body = new ReadableStream<Uint8Array>({
    async start(controller) {
      const pipe = async (stream: ReadableStream<Uint8Array>) => {
        const reader = stream.getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          controller.enqueue(value);
        }
      };
      try {
        await pipe(first.body!);
        if (restReq) {
          const rest = await restReq;
          if (rest.ok && rest.body) await pipe(rest.body);
          else console.error("[device-talk] tts rest", rest.status);
        }
      } catch (err) {
        console.error("[device-talk] stream", err instanceof Error ? err.message : err);
      }
      controller.close();
    },
  });

  return new NextResponse(body, {
    status: 200,
    headers: {
      "content-type": "audio/L16; rate=16000; channels=1",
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
  request: NextRequest,
): Promise<{ bytes: ArrayBuffer } | { error: string; status: number }> {
  const type = request.headers.get("content-type") ?? "";
  let bytes: ArrayBuffer;
  if (type.startsWith("multipart/form-data")) {
    const form = await request.formData().catch(() => null);
    const file = form?.get("audio") ?? form?.get("recording");
    if (!(file instanceof File)) return { error: "An `audio` part is required.", status: 400 };
    bytes = await file.arrayBuffer();
  } else {
    bytes = await request.arrayBuffer();
  }
  if (bytes.byteLength < 44 + 3200) return { error: "Audio is empty or shorter than 0.1 s.", status: 400 };
  if (bytes.byteLength > MAX_AUDIO_BYTES) return { error: "Audio is over 4 MB; keep a turn under 2 minutes.", status: 413 };
  return { bytes };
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

/** Same three views + buffer + page index the app injects (BrainClient.promptBlock), capped for voice. */
async function brainBlock(): Promise<string> {
  const owner =
    process.env.ARCA_DEVICE_TALK_OWNER?.trim() ||
    (process.env.ARCA_HARDWARE_MAIL_TO?.trim() ? `email:${process.env.ARCA_HARDWARE_MAIL_TO.trim().toLowerCase()}` : "");
  const client = db();
  if (!owner || !client) return "";

  const [views, buffer, pages] = await Promise.all([
    client.select().from(memoryViews).where(eq(memoryViews.owner, owner)),
    client
      .select({ text: memoryEntries.text })
      .from(memoryEntries)
      .where(and(eq(memoryEntries.owner, owner), isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)))
      .orderBy(desc(memoryEntries.createdAt))
      .limit(20),
    client
      .select({ slug: memoryPages.slug, summary: memoryPages.summary })
      .from(memoryPages)
      .where(eq(memoryPages.owner, owner))
      .orderBy(desc(memoryPages.updatedAt))
      .limit(30),
  ]);

  const sections: string[] = [];
  for (const name of ["essentials", "threads", "recent"]) {
    const body = views.find((v) => v.name === name)?.body;
    if (body) sections.push(`## ${name}\n${body.slice(0, 3000)}`);
  }
  if (buffer.length) sections.push(`## 최근 기억\n${buffer.map((b) => `- ${b.text}`).join("\n")}`);
  if (pages.length) sections.push(`## 기억 페이지\n${pages.map((p) => `- ${p.slug} — ${p.summary}`).join("\n")}`);
  if (!sections.length) return "";
  return `\n\n네가 이미 아는 사용자에 대한 기억이야. 자연스럽게 쓰고, 그대로 읊지 마:\n${sections.join("\n\n")}`;
}

function enc(s: string): string {
  return encodeURIComponent(s).slice(0, 3800);
}
