import { NextRequest, NextResponse } from "next/server";

import { resolveIdentity } from "@/lib/arca/identity";
import { authorizeInvite } from "@/lib/cloud";
import { checkTranscribeCap } from "@/lib/arca/monthly-limits";
import { reserveCloudUsage } from "@/lib/cloud-meter";
import { studioDownBody, studioTranscribe, transcribeBackend } from "@/lib/arca/studio";
import { reserveQuota } from "@/lib/arca/quota";
import { finishUsageAttempt } from "@/lib/arca/usage";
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
  // A logged-in tenant keeps its organization quota. A device credential
  // alongside a grant is optional entitlement proof, not a second meter.
  const invite = identity?.kind === "tenant" ? null : authorizeInvite(request);
  if (!identity && !invite) {
    return NextResponse.json({ error: "Unknown device." }, { status: 401 });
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

  const studio = transcribeBackend() === "studio";
  const scribe = asString(form.get("engine")) === "scribe";
  const model = studio ? "studio" : scribe ? elevenLabsModel() : process.env.ARCA_TRANSCRIBE_MODEL?.trim() || "whisper-1";
  const key = studio ? undefined : scribe ? elevenLabsKey() : openAiKey();
  if (!studio && !key) {
    return NextResponse.json(
      { error: "ARCA Cloud has no transcription key configured." },
      { status: scribe ? 501 : 503 },
    );
  }

  const admission = invite
    ? await reserveCloudUsage(invite.email, "transcribe", {
      model,
      checkMonthly: (tx, owner, now) => checkTranscribeCap(tx, owner, now, identity?.deviceId ?? undefined),
    })
    : await reserveQuota(identity!, { kind: "transcribe", model });
  if ("response" in admission) return admission.response;
  const { attempt } = admission;

  try {
    if (studio) {
      const result = await studioTranscribe(file, {
        language: asString(form.get("language")) ?? "ko",
        prompt: asString(form.get("prompt")),
      });
      if (!result.ok) {
        await finishUsageAttempt(attempt, { ok: false, error: `Studio HTTP ${result.status}` });
        if (result.status === 400) {
          return NextResponse.json({ error: result.reason || "The audio could not be decoded." }, { status: 400 });
        }
        return NextResponse.json(studioDownBody(result.reason), {
          status: 503, headers: { "cache-control": "no-store", "retry-after": "30" },
        });
      }
      const t = result.transcript;
      await finishUsageAttempt(attempt, { ok: true, model: t.model, audioSeconds: billableDuration(t.duration) });
      return NextResponse.json({
        text: t.text || t.segments.map((s) => s.text).join(" "),
        duration: t.duration,
        segments: t.segments.filter((s) => s.text.trim().length > 0),
      });
    }

    const result = scribe
      ? await transcribeScribe(file, key!, model, form)
      : await transcribeWhisper(file, key!, model, form);
    if (!result.ok) {
      await finishUsageAttempt(attempt, { ok: false, error: `HTTP ${result.status}` });
      // Bad input won't get better on retry; only upstream trouble becomes 502.
      const status = result.status >= 400 && result.status < 500 && result.status !== 429 ? 400 : 502;
      return NextResponse.json({ error: result.detail }, { status });
    }
    // Scribe returns word timestamps, not the decoded clip length. Its text
    // duration remains in the API response for stitching, but is not a bill.
    await finishUsageAttempt(attempt, { ok: true, audioSeconds: scribe ? undefined : billableDuration(result.body.duration) });
    return NextResponse.json(result.body);
  } catch {
    await finishUsageAttempt(attempt, { ok: false, error: "upstream request failed" });
    return studio
      ? NextResponse.json(studioDownBody("studio_unavailable"), { status: 503, headers: { "cache-control": "no-store", "retry-after": "30" } })
      : NextResponse.json({ error: "ARCA Cloud could not reach its transcription provider." }, { status: 502 });
  }
}

function billableDuration(seconds: number | undefined): number | undefined {
  return typeof seconds === "number" && Number.isFinite(seconds) && seconds > 0 ? seconds : undefined;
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
