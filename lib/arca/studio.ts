/**
 * Arca Labs' own Mac Studio as the transcription backend.
 *
 * Behind a flag so production is unchanged until Min approves:
 *   ARCA_TRANSCRIBE_BACKEND = "openai" (default, today's whisper-1 path) | "studio"
 *   ARCA_STUDIO_STT_URL     = https://arca-studio-stt.arca-labs.workers.dev
 *   ARCA_STUDIO_STT_TOKEN   = bearer token the Studio service checks
 *   ARCA_STUDIO_STT_TIMEOUT_MS (default 110000; the app gives up on a chunk at 120 s)
 *
 * With "studio" there is deliberately NO OpenAI fallback: when the Studio is
 * unreachable, busy, or errors, the route answers 503 and the app does what
 * it already does for a cloud outage — retry the chunk a few times, then
 * transcribe on the device (`FallbackTranscriber`) or keep the live
 * transcript and mark the pass for a later retry. Audio never leaves the
 * phone's store in any of these cases.
 *
 * The Studio service (`services/studio-stt`) runs mlx-whisper large-v3-turbo
 * with Silero VAD, one job at a time at low priority, reached through a
 * Cloudflare Tunnel (no open port on the Studio).
 */

export type TranscribeBackend = "openai" | "studio";

export function transcribeBackend(env: Record<string, string | undefined> = process.env): TranscribeBackend {
  return env.ARCA_TRANSCRIBE_BACKEND?.trim().toLowerCase() === "studio" ? "studio" : "openai";
}

export interface StudioTranscript {
  text: string;
  duration?: number;
  segments: { text: string; start: number; end: number }[];
  model: string;
}

export type StudioResult =
  | { ok: true; transcript: StudioTranscript }
  | { ok: false; status: number; reason: string };

export async function studioTranscribe(
  file: File,
  opts: { language?: string; prompt?: string },
  env: Record<string, string | undefined> = process.env,
): Promise<StudioResult> {
  const base = env.ARCA_STUDIO_STT_URL?.trim().replace(/\/$/, "");
  const token = env.ARCA_STUDIO_STT_TOKEN?.trim();
  if (!base || !token) return { ok: false, status: 503, reason: "studio_not_configured" };

  const form = new FormData();
  form.set("file", file, file.name || "clip.m4a");
  if (opts.language) form.set("language", opts.language);
  if (opts.prompt) form.set("prompt", opts.prompt);

  const timeoutMs = Number(env.ARCA_STUDIO_STT_TIMEOUT_MS) || 110_000;
  try {
    const res = await fetch(`${base}/v1/transcribe`, {
      method: "POST",
      headers: { authorization: `Bearer ${token}` },
      body: form,
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (res.status === 400 || res.status === 413) {
      // Undecodable or oversized audio fails the same way every time.
      return { ok: false, status: 400, reason: (await res.text()).slice(0, 200) };
    }
    if (!res.ok) {
      return { ok: false, status: 503, reason: `studio_${res.status}` };
    }
    const body = (await res.json()) as Partial<StudioTranscript>;
    return {
      ok: true,
      transcript: {
        text: String(body.text ?? ""),
        duration: typeof body.duration === "number" ? body.duration : undefined,
        segments: Array.isArray(body.segments) ? body.segments : [],
        model: String(body.model ?? "studio"),
      },
    };
  } catch (err) {
    const name = err instanceof Error ? err.name : "error";
    return { ok: false, status: 503, reason: name === "TimeoutError" ? "studio_timeout" : "studio_unreachable" };
  }
}

/** Body for a Studio-side failure, in the `{error:{message}}` shape the app reads. */
export function studioDownBody(reason: string) {
  return {
    type: "error",
    error: {
      type: "overloaded_error",
      code: "transcribe_server_unavailable",
      message:
        "받아쓰기 서버에 지금 연결할 수 없어요. 녹음은 기기에 그대로 있고, 기기에서 받아 적을게요. / " +
        "The transcription server is unavailable right now. Your recording stays on this device and is transcribed on-device.",
    },
    reason,
  };
}
