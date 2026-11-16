import { NextRequest, NextResponse } from "next/server";

import { resolveIdentity } from "@/lib/arca/identity";
import { authorizeInvite } from "@/lib/cloud";
import { meterCloud } from "@/lib/cloud-meter";
import { checkTranscribeCap } from "@/lib/arca/monthly-limits";
import { studioDownBody, studioTranscribe, transcribeBackend } from "@/lib/arca/studio";
import { checkQuota, quotaDenialResponseBody, resolveQuotaSubject } from "@/lib/arca/quota";
import { record } from "@/lib/arca/usage";
import { elevenLabsKey, elevenLabsModel, openAiKey } from "@/lib/config";
import { sanitizeKeyterms, scribeSegments, type AppSegment, type ScribeWord } from "@/lib/transcription/scribe-segments";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

/**
 * Vercel refuses request bodies over 4.5MB before this code runs, so the app
 * sends ~5-minute 32kbps chunks (~1.2MB) cut at pauses (`SpeechChunker.swift`).
 */
const MAX_BYTES = 4 * 1024 * 1024;

/**
 * Transcription proxy.
 *
 * Meters against the caller's plan (Phase 4) — a signed-in tenant against
 * their organization's monthly quota, an anonymous device against the free
 * tier's. It exists for two reasons beyond that: the provider keys stay
 * server-side, and every clip that passes through becomes a usage record —
 * which is how "time spent with ARCA", the traction metric, gets counted at all.
 *
 * Chunking and loudness normalisation stay on the device. Vercel's runtime has
 * no ffmpeg, and the app already has AVFoundation, so the client sends
 * already-prepared clips and this forwards one at a time.
 *
 * Two engines. `engine=scribe` (ElevenLabs Scribe v2, the app's default) and
 * the whisper-1 fallback — not the diarizing OpenAI model: on far-field Korean
 * room audio `gpt-4o-transcribe-diarize` measured 9% Hangul and looped on
 * hallucinated English. Both answer in the same `{text, segments}` shape;
 * Scribe segments also carry `speaker`.
 */
export async function POST(request: NextRequest) {
  // The iPhone/Mac app's beta testers hold an invite code (`x-api-key`), the
  // same credential the Anthropic and Composio proxies take — that is how the
  // cloud pass works for people who own no OpenAI key.
  const identity = await resolveIdentity(request);
  const invite = identity ? null : authorizeInvite(request);
  if (!identity && !invite) {
    return NextResponse.json({ error: "Unknown device." }, { status: 401 });
  }
  const deviceId = identity?.kind === "device" ? identity.deviceId : identity?.deviceId ?? undefined;
  const organizationId = identity?.kind === "tenant" ? identity.organizationId : undefined;
  const userId = identity?.kind === "tenant" ? identity.userId : undefined;

  if (identity) {
    const quotaSubject = await resolveQuotaSubject(identity);
    const denial = await checkQuota(quotaSubject);
    if (denial) {
      return NextResponse.json(quotaDenialResponseBody(denial), { status: 429 });
    }
  }

  // Free cloud transcription is capped by audio minutes per month (before the
  // body is parsed, and before meterCloud records anything). 402 is not a
  // retryable status in the app, so it moves straight to on-device
  // transcription instead of re-sending the chunk.
  if (invite) {
    const capped = await checkTranscribeCap(invite.email);
    if (capped) return capped;
  }

  const backend = transcribeBackend();
  if (backend === "studio") {
    return transcribeOnStudio(request, { invite, deviceId, userId, organizationId });
  }

  let form: FormData;
  try {
    form = await request.formData();
  } catch {
    return NextResponse.json({ error: "multipart/form-data body required." }, { status: 400 });
  }

  const file = form.get("file");
  if (!(file instanceof File) || file.size === 0) {
    return NextResponse.json({ error: "A non-empty `file` part is required." }, { status: 400 });
  }
  if (file.size > MAX_BYTES) {
    return NextResponse.json(
      { error: `Clip is ${(file.size / 1024 / 1024).toFixed(1)}MB — split it below 4MB.` },
      { status: 413 },
    );
  }

  // `engine=scribe` is the app's default since 2026-10 (bench/asr/RESULTS-v2.md):
  // whisper-1 pinned to Korean transcribed Japanese, Chinese and English
  // speech as Korean, while Scribe v2 with language auto-detect kept every
  // script and diarizes. Whisper stays as the app's fallback path.
  const scribe = asString(form.get("engine")) === "scribe";
  const audioSeconds = Number(asString(form.get("audioSeconds")) ?? "") || undefined;
  const model = scribe
    ? elevenLabsModel()
    : process.env.ARCA_TRANSCRIBE_MODEL?.trim() || "whisper-1";
  const key = scribe ? elevenLabsKey() : openAiKey();
  if (!key) {
    // A missing Scribe key answers 501, which the app doesn't retry: it goes
    // straight to its whisper fallback instead of waiting out four retries.
    return NextResponse.json(
      { error: "ARCA Cloud has no transcription key configured." },
      { status: scribe ? 501 : 503 },
    );
  }

  // Invite and free-tier callers ride the same spend brake as the other cloud
  // proxies; that call is also their usage record, so the ones below skip them.
  if (invite) {
    const limited = await meterCloud(invite.email, "transcribe", { model, audioSeconds });
    if (limited) return limited;
  }

  try {
    const result = scribe
      ? await transcribeScribe(file, key, model, form)
      : await transcribeWhisper(file, key, model, form);

    if (!result.ok) {
      if (!invite) {
        await record({
          deviceId, userId, organizationId, kind: "transcribe", model, audioSeconds, ok: false,
          error: `HTTP ${result.status}: ${result.detail}`,
        });
      }
      // A 4xx (bad or too-short audio) will fail the same way on retry, so it
      // passes through as-is; only upstream trouble becomes a retryable 502.
      const status = result.status >= 400 && result.status < 500 && result.status !== 429 ? 400 : 502;
      return NextResponse.json({ error: result.detail }, { status });
    }

    if (!invite) {
      await record({
        deviceId, userId, organizationId, kind: "transcribe", model,
        audioSeconds: audioSeconds ?? result.body.duration,
        ok: true,
      });
    }
    return NextResponse.json(result.body);
  } catch (err: unknown) {
    const message = err instanceof Error ? err.message : String(err);
    if (!invite) {
      await record({
        deviceId, userId, organizationId, kind: "transcribe", model, audioSeconds, ok: false,
        error: message.slice(0, 200),
      });
    }
    return NextResponse.json({ error: message }, { status: 502 });
  }
}

type Upstream =
  | {
      ok: true;
      body: { text: string; duration?: number; language?: string; segments: AppSegment[] };
    }
  | { ok: false; status: number; detail: string };

/** ElevenLabs Scribe: no `language_code` (auto-detect, so a sentence in
 *  Japanese stays Japanese), diarized, word timestamps, and the meeting's
 *  names and product words as `keyterms`. */
async function transcribeScribe(file: File, key: string, model: string, form: FormData): Promise<Upstream> {
  const upstream = new FormData();
  upstream.set("model_id", model);
  upstream.set("file", file, file.name || "clip.m4a");
  upstream.set("diarize", "true");
  upstream.set("timestamps_granularity", "word");
  upstream.set("tag_audio_events", "false");
  for (const term of sanitizeKeyterms(form.getAll("keyterms"))) upstream.append("keyterms", term);

  const response = await fetch("https://api.elevenlabs.io/v1/speech-to-text", {
    method: "POST",
    headers: { "xi-api-key": key },
    body: upstream,
  });
  if (!response.ok) {
    return { ok: false, status: response.status, detail: (await response.text()).slice(0, 300) };
  }
  const payload = (await response.json()) as { language_code?: string; text?: string; words?: ScribeWord[] };
  const words = payload.words ?? [];
  const segments = scribeSegments(words);
  return {
    ok: true,
    body: {
      text: payload.text ?? segments.map((s) => s.text).join(" "),
      duration: words.at(-1)?.end,
      language: payload.language_code,
      segments,
    },
  };
}

async function transcribeWhisper(file: File, key: string, model: string, form: FormData): Promise<Upstream> {
  const language = asString(form.get("language")) ?? "ko";
  const prompt = asString(form.get("prompt"));

  const upstream = new FormData();
  upstream.set("file", file, file.name || "clip.mp3");
  upstream.set("model", model);
  upstream.set("response_format", "verbose_json");
  // "auto" lets whisper detect the language. The app sends it for the short
  // stretches the Korean-hinted pass came back empty on — a sentence said in
  // English, which a forced `language=ko` silently drops.
  if (language !== "auto") upstream.set("language", language);
  // Deterministic decoding — sampling is what produces whisper's repetition
  // loops on quiet passages.
  upstream.set("temperature", "0");
  if (prompt) upstream.set("prompt", prompt);

  const response = await fetch("https://api.openai.com/v1/audio/transcriptions", {
    method: "POST",
    headers: { Authorization: `Bearer ${key}` },
    body: upstream,
  });
  if (!response.ok) {
    return { ok: false, status: response.status, detail: (await response.text()).slice(0, 300) };
  }
  const payload = (await response.json()) as {
    text?: string;
    duration?: number;
    segments?: { text?: string; start?: number; end?: number }[];
  };
  const segments = (payload.segments ?? [])
    .map((s) => ({
      text: (s.text ?? "").trim(),
      start: s.start ?? 0,
      end: s.end ?? s.start ?? 0,
    }))
    .filter((s) => s.text.length > 0);
  return {
    ok: true,
    body: { text: payload.text ?? segments.map((s) => s.text).join(" "), duration: payload.duration, segments },
  };
}

function asString(value: FormDataEntryValue | null): string | undefined {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : undefined;
}

/**
 * `ARCA_TRANSCRIBE_BACKEND=studio`: the clip goes to Arca Labs' Mac Studio,
 * never to OpenAI. Any Studio failure is a 503 with no fallback provider; the
 * app retries, then transcribes on-device. Usage is recorded only after a
 * successful pass, so an outage doesn't spend anyone's monthly minutes.
 */
async function transcribeOnStudio(
  request: NextRequest,
  who: { invite: { email: string } | null; deviceId?: string; userId?: string; organizationId?: string },
) {
  let form: FormData;
  try {
    form = await request.formData();
  } catch {
    return NextResponse.json({ error: "multipart/form-data body required." }, { status: 400 });
  }
  const file = form.get("file");
  if (!(file instanceof File) || file.size === 0) {
    return NextResponse.json({ error: "A non-empty `file` part is required." }, { status: 400 });
  }
  if (file.size > MAX_BYTES) {
    return NextResponse.json(
      { error: `Clip is ${(file.size / 1024 / 1024).toFixed(1)}MB — split it below 4MB.` },
      { status: 413 },
    );
  }
  const language = asString(form.get("language")) ?? "ko";
  const prompt = asString(form.get("prompt"));
  const audioSeconds = Number(asString(form.get("audioSeconds")) ?? "") || undefined;

  // Spend brake (per-minute / per-day request ceilings) without writing the
  // usage row yet.
  if (who.invite) {
    const limited = await meterCloud(who.invite.email, "transcribe", {}, { record: false });
    if (limited) return limited;
  }

  const result = await studioTranscribe(file, { language, prompt });
  if (!result.ok) {
    console.log(`arca.transcribe.studio_failed ${JSON.stringify({ status: result.status, reason: result.reason })}`);
    if (result.status === 400) {
      return NextResponse.json({ error: result.reason || "The audio could not be decoded." }, { status: 400 });
    }
    return NextResponse.json(studioDownBody(result.reason), {
      status: 503,
      headers: { "cache-control": "no-store", "retry-after": "30" },
    });
  }

  const t = result.transcript;
  const seconds = audioSeconds ?? t.duration;
  await record({
    ...(who.invite ? { owner: `email:${who.invite.email}` } : {}),
    deviceId: who.invite ? undefined : who.deviceId,
    userId: who.userId,
    organizationId: who.organizationId,
    kind: "transcribe",
    model: t.model,
    audioSeconds: seconds,
    ok: true,
  });
  return NextResponse.json({
    text: t.text || t.segments.map((s) => s.text).join(" "),
    duration: t.duration,
    segments: t.segments.filter((s) => s.text.trim().length > 0),
  });
}
