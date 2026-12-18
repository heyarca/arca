import { AudioPreflightError, normalizeCappedAudio } from "@/lib/arca/canonical-audio";
import { reserveTranscribeDuration } from "@/lib/arca/monthly-limits";
import type { ProviderAuth } from "@/lib/arca/provider-grants";
import { finishUsageAttempt, type UsageAttempt } from "@/lib/arca/usage";

/** Preflight and store the hold before the provider can see any audio. */
export async function dispatchMeteredAudio<T extends { ok: boolean; status?: number }>(options: {
  file: File;
  signal: AbortSignal;
  attempt: UsageAttempt;
  invite: ProviderAuth;
  monthlySeconds: number;
  dispatch: (file: File) => Promise<T>;
  normalize?: typeof normalizeCappedAudio;
}): Promise<{ response: Response } | { result: T }> {
  const { file, signal, attempt, invite, monthlySeconds, dispatch, normalize = normalizeCappedAudio } = options;
  let normalized: Awaited<ReturnType<typeof normalizeCappedAudio>>;
  try {
    normalized = await normalize(file, signal);
  } catch (err) {
    const status = err instanceof AudioPreflightError ? err.status : 503;
    await finishUsageAttempt(attempt, { ok: false, error: `audio preflight HTTP ${status}` });
    const message = status === 413
      ? "This clip is longer than the cloud transcription limit. Split it or transcribe on this device."
      : status === 415
        ? "ARCA Cloud could not read this clip. Use on-device transcription."
        : "Cloud transcription is temporarily unavailable. Your recording stays on this device.";
    return { response: Response.json({ error: { code: "audio_preflight_failed", message } }, {
      status, headers: { "cache-control": "no-store", ...(status === 503 ? { "retry-after": "30" } : {}) },
    }) };
  }
  const denied = await reserveTranscribeDuration(attempt, invite, monthlySeconds, normalized.seconds);
  if (denied || signal.aborted) {
    await finishUsageAttempt(attempt, { ok: false, error: denied ? "audio reservation denied" : "request cancelled before dispatch" });
    return { response: denied ?? Response.json({ error: "Request cancelled before transcription." }, { status: 503 }) };
  }
  // Deliberately leave the hold in place if dispatch throws. The provider
  // may have received the request even if we did not receive its response.
  const result = await dispatch(normalized.file);
  if (result.ok) {
    await finishUsageAttempt(attempt, { ok: true, audioSeconds: normalized.seconds });
  } else if (result.status && result.status >= 400 && result.status < 500 && result.status !== 408) {
    await finishUsageAttempt(attempt, { ok: false, error: `transcription provider rejected HTTP ${result.status}` });
  }
  // Provider timeouts or server errors may still have consumed backend work.
  return { result };
}
