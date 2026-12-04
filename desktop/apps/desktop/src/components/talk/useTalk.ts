import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { microphone } from "./microphone";
import { TalkSession, type TalkPhase, type TalkServices, type TalkView } from "./session";

import type { ChatSelection } from "../../data/contract";

type Execute = (text: string, callbacks: {
  onDispatched(): void;
  onCompleted(reply: string): void;
}) => Promise<boolean>;

/** `shortcuts`: ⌥Space and Escape drive this session (the composer's); the notch's has its own controls. */
export function useTalk(api: TalkServices | undefined, generation: number, execute: Execute, busy: boolean, selection?: ChatSelection, shortcuts = true) {
  const active = useRef<TalkSession | null>(null);
  const latest = useRef(execute);
  latest.current = execute;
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
    let voiceId: string | undefined;
    const session: TalkSession = new TalkSession(api, {
      phase: phaseChanged,
      level: value => {
        const step = Math.min(12, Math.round(value * 108));
        if (step !== lastLevel) meter.current?.style.setProperty("--talk-level", String(step / 12));
        lastLevel = step;
      },
      draft: setDraft,
      send: async (text, delta) => {
        if (!voiceId || !api.voiceTurn) return false;
        const turn = session.turnNumber;
        const language = session.replyLanguage;
        const ko = language === "ko";
        const outcome = await api.voiceTurn(voiceId, text, delta);
        if (session.lifetime.signal.aborted || turn !== session.turnNumber) return false;
        if (outcome === "done") return true;
        const id = voiceId;
        // Release the voice conversation at dispatch. The project can keep working during later turns.
        return new Promise<boolean>(resolve => {
          let completed = false;
          const failed = () => {
            if (!completed) session.notify(language, async () => ko ? "프로젝트 요청을 마치지 못했어요. 채팅을 확인해 주세요." : "The project request did not finish. Check the chat.");
            resolve(true);
          };
          void latest.current(text, {
            onDispatched: () => {
              delta(ko ? "프로젝트에서 시작했어요." : "Started in your project.");
              resolve(true);
            },
            onCompleted: reply => {
              completed = true;
              session.notify(language, async () => {
                const fallback = ko ? "작업이 끝났어요. 결과는 채팅에서 확인해 주세요." : "The run finished. The result is in your chat.";
                // Bound project content to one short-lived summary request; it never enters voice history.
                const excerpt = Array.from(reply).slice(-1900).join("").trim();
                if (!excerpt) return fallback;
                let summary = "";
                try {
                  await api.voiceTurn!(id, excerpt, part => { summary += part; }, language);
                  return summary.trim() || fallback;
                } catch { return fallback; }
              });
            },
          }).then(ok => { if (!ok) failed(); else resolve(true); }, failed);
        });
      },
      // Barge-in stops playback. A project run already accepted remains independent.
      interrupt: () => {},
      error: reason => { stop(); setError(reason); },
    });
    active.current = session;
    const timer = setTimeout(() => session.fail("timeout"), 15000);
    session.lifetime.signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
    try {
      try {
        if (!api.openChat || !api.closeChat) throw new Error("Voice session unavailable");
        const { id } = await api.openChat(selection);
        const close = () => { void api.closeChat!(id).catch(() => {}); };
        if (session.lifetime.signal.aborted) { close(); return; }
        voiceId = id;
        session.lifetime.signal.addEventListener("abort", close, { once: true });
      } catch { session.fail("provider"); return; }
      try {
        await api.prepare(session.lifetime.signal);
      } catch { session.fail("voice"); return; }
      if (session.lifetime.signal.aborted) return;
      try {
        session.microphonePlayback = await microphone(session.lifetime.signal, session.frame, () => session.fail("mic"));
        if (!session.lifetime.signal.aborted) phaseChanged("listening");
      } catch { session.fail("mic"); }
    } finally { clearTimeout(timer); }
  }, [api, busy, selection, stop]);

  useEffect(() => {
    if (!api || !shortcuts) return;
    function key(event: KeyboardEvent) {
      if (event.repeat || event.isComposing) return;
      if (event.altKey && !event.metaKey && !event.ctrlKey && !event.shiftKey && event.code === "Space") {
        event.preventDefault(); void toggle();
      } else if (event.key === "Escape" && active.current) { event.preventDefault(); stop(); }
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [api, toggle, stop, shortcuts]);
  return { phase, draft, error, meter, toggle, stop };
}
