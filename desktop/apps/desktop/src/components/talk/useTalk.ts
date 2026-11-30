import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { microphone } from "./microphone";
import { TalkSession, type TalkPhase, type TalkServices, type TalkView } from "./session";

export function useTalk(api: TalkServices | undefined, generation: number, callbacks: Pick<TalkView, "send" | "interrupt">, busy: boolean) {
  const active = useRef<TalkSession | null>(null);
  const latest = useRef(callbacks);
  latest.current = callbacks;
  const [phase, phaseChanged] = useState<TalkPhase | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<Parameters<TalkView["error"]>[0] | null>(null);
  const meter = useRef<HTMLSpanElement>(null);
  const stop = useCallback(() => {
    active.current?.close();
    active.current = null;
    phaseChanged(null);
  }, []);
  useLayoutEffect(() => { setError(null); return stop; }, [api, generation, stop]);

  const toggle = useCallback(async () => {
    if (active.current) { stop(); return; }
    if (!api || busy) return;
    setError(null);
    phaseChanged("preparing");
    let lastLevel = -1;
    const session = new TalkSession(api, {
      phase: phaseChanged,
      level: value => {
        const step = Math.min(12, Math.round(value * 108));
        if (step !== lastLevel) meter.current?.style.setProperty("--talk-level", String(step / 12));
        lastLevel = step;
      },
      draft: setDraft,
      send: (text, delta) => latest.current.send(text, delta),
      interrupt: () => latest.current.interrupt(),
      error: reason => { stop(); setError(reason); },
    });
    active.current = session;
    try {
      await api.prepare();
    } catch { session.fail("voice"); return; }
    if (session.lifetime.signal.aborted) return;
    try {
      session.microphonePlayback = await microphone(session.lifetime.signal, session.frame, () => session.fail("mic"));
      if (!session.lifetime.signal.aborted) phaseChanged("listening");
    } catch { session.fail("mic"); }
  }, [api, busy, stop]);

  useEffect(() => {
    if (!api) return;
    function key(event: KeyboardEvent) {
      if (event.repeat || event.isComposing) return;
      if (event.altKey && !event.metaKey && !event.ctrlKey && !event.shiftKey && event.code === "Space") {
        event.preventDefault(); void toggle();
      } else if (event.key === "Escape" && active.current) { event.preventDefault(); stop(); }
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [api, toggle, stop]);
  return { phase, draft, error, meter, toggle };
}
