import { useCallback, useEffect, useRef, useState } from "react";
import { VoiceActivity, wav, type MicFrame } from "./audio";
import { microphone } from "./microphone";
import type { TalkServices } from "./session";

/** "writing": the microphone is off, and the last words are still being turned into text. */
export type DictationPhase = "starting" | "listening" | "writing";
type Session = { finish(): boolean; end(): void };

/** The speech model takes 16 seconds at once. A longer stretch without a pause is cut at the next short gap, so
 *  that no word is, and in any case before the limit. */
const LONG = 16000 * 12;
const LONGEST = 16000 * 15;
/** Fewer loud frames than this (160 ms) are a click or a cough, and the model would make words of it. */
const LEAST = 4;
/** A microphone nobody speaks into is turned off. */
const FORGOTTEN_MS = 60_000;
/** The speech model loads in less than this. After it, it is being downloaded. */
const SLOW_MS = 3_000;

/// Speech to text for the message box, all on this Mac. What is said goes to `write` phrase by phrase, in the
/// order it was said, and nothing here sends it.
export function useDictation(api: Pick<TalkServices, "prepare" | "recognize"> | undefined, write: (text: string) => void) {
  const [phase, setPhase] = useState<DictationPhase | null>(null);
  const [slow, setSlow] = useState(false);
  const [error, setError] = useState<"mic" | "speech" | null>(null);
  const meter = useRef<HTMLSpanElement>(null);
  const active = useRef<Session | null>(null);
  const writer = useRef(write);
  writer.current = write;

  const start = useCallback(() => {
    if (!api) return;
    const life = new AbortController(), mic = new AbortController();
    const vad = new VoiceActivity();
    let heard: Float32Array[] = [];
    let samples = 0, loud = 0, waiting = 0, step = -1;
    let speaking = false;
    let forgotten: ReturnType<typeof setTimeout> | undefined;
    const late = setTimeout(() => setSlow(true), SLOW_MS);
    const end = (why?: "mic" | "speech") => {
      if (life.signal.aborted) return;
      life.abort();
      mic.abort();
      clearTimeout(forgotten);
      clearTimeout(late);
      active.current = null;
      setPhase(null);
      setSlow(false);
      if (why) setError(why);
    };
    // The microphone opens at once, and the first phrase waits for the speech model.
    let queue: Promise<void> = api.prepare(life.signal).then(() => { clearTimeout(late); setSlow(false); });
    queue.catch(() => end("speech"));
    const cut = () => {
      const phrase = heard, words = loud >= LEAST;
      heard = [];
      samples = loud = 0;
      if (!words) return;
      waiting++;
      queue = queue.then(async () => {
        const { text } = await api.recognize(wav(phrase), life.signal);
        if (life.signal.aborted) return;
        waiting--;
        if (text.trim()) writer.current(text.trim());
        if (!waiting && mic.signal.aborted) end();
      });
      queue.catch(() => end("speech"));
    };
    const finish = () => {
      mic.abort();
      clearTimeout(forgotten);
      if (speaking) { speaking = false; cut(); }
      if (waiting) { setPhase("writing"); return false; }
      end();
      return true;
    };
    const listenOn = () => { clearTimeout(forgotten); forgotten = setTimeout(finish, FORGOTTEN_MS); };
    const hear = (frame: MicFrame) => {
      if (mic.signal.aborted) return;
      const level = Math.min(12, Math.round(frame.level * 108));
      if (level !== step) meter.current?.style.setProperty("--talk-level", String((step = level) / 12));
      const event = vad.push(frame);
      // It takes two loud frames to begin; this is the first of them.
      if (event.start) { speaking = true; loud = 1; }
      if (event.voiced) { loud++; listenOn(); }
      if (!speaking) return;
      for (const pcm of event.frames) { heard.push(pcm); samples += pcm.length; }
      if (event.end) { speaking = false; cut(); }
      else if (samples >= LONGEST || samples >= LONG && !event.voiced) cut();
    };
    active.current = { finish, end };
    setError(null);
    setPhase("starting");
    listenOn();
    void microphone(mic.signal, hear, () => { setError("mic"); finish(); }).then(
      () => { if (!mic.signal.aborted) setPhase("listening"); },
      () => { if (!mic.signal.aborted) end("mic"); });
  }, [api]);

  /** Turns the microphone off and keeps what was said. False while words are still on their way. */
  const finish = useCallback(() => {
    if (active.current) return active.current.finish();
    setError(null);
    return true;
  }, []);
  /** Starts, or ends. Pressed once more while the last words are written, it gives up on them. */
  const toggle = useCallback(() => {
    if (!active.current) start();
    else if (phase === "writing") active.current.end();
    else active.current.finish();
  }, [phase, start]);

  useEffect(() => () => active.current?.end(), []);
  useEffect(() => {
    if (!phase) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      finish();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [phase, finish]);
  return { phase, slow, error, meter, toggle, finish };
}
