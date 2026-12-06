/** Pure gesture maths for petting the character, kept free of the DOM so it can be tested. */
export type StrokeSample = { x: number; y: number; t: number };
export type StrokeReading = { turns: number; stroking: boolean };

export const STROKE_WINDOW_MS = 1_200;
export const TAP_BURST_COUNT = 4;
export const TAP_BURST_MS = 1_600;

/**
 * Counts the direction changes in the last `windowMs` of a pointer path. A change only counts once the
 * pointer has travelled `minTravel` px since the last one, so jitter never reads as a stroke.
 * `stroking` is true once there are `minTurns` changes (back and forth, twice).
 */
export function detectStroke(samples: readonly StrokeSample[], { minTravel, minTurns = 2, windowMs = STROKE_WINDOW_MS }: {
  minTravel: number; minTurns?: number; windowMs?: number;
}): StrokeReading {
  const last = samples[samples.length - 1];
  if (!last) return { turns: 0, stroking: false };
  let anchor: StrokeSample | null = null;
  let heading: { x: number; y: number } | null = null;
  let turns = 0;
  for (const sample of samples) {
    if (last.t - sample.t > windowMs) continue;
    if (!anchor) { anchor = sample; continue; }
    const step = { x: sample.x - anchor.x, y: sample.y - anchor.y };
    if (Math.hypot(step.x, step.y) < minTravel) continue;
    if (heading && heading.x * step.x + heading.y * step.y < 0) turns++;
    heading = step;
    anchor = sample;
  }
  return { turns, stroking: turns >= minTurns };
}

/** Keeps only the samples still inside the stroke window (mutates and returns `samples`). */
export function trimSamples(samples: StrokeSample[], now: number, windowMs = STROKE_WINDOW_MS) {
  let drop = 0;
  while (drop < samples.length && now - samples[drop]!.t > windowMs) drop++;
  if (drop) samples.splice(0, drop);
  return samples;
}

/** True when `count` taps landed within `windowMs` of the newest one: the pet gets dizzy and giggly. */
export function isTapBurst(times: readonly number[], count = TAP_BURST_COUNT, windowMs = TAP_BURST_MS) {
  if (times.length < count) return false;
  return times[times.length - 1]! - times[times.length - count]! <= windowMs;
}
