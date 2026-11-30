import { pollWhileVisible } from "../data/visiblePolling";
import { useEffect, useRef, useState } from "react";
import characterBody from "../assets/character/arca-character-body.png";
import { useLanguage } from "../strings/language";
import "../styles/chat-motion.css";

function reducedMotion() {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/// Streamed text revealed at a steady pace: chunks from the provider arrive in bursts, the
/// reveal catches up in proportion to how far behind it is, so text flows instead of jumping.
/// Reduced motion shows the text as it arrives.
export function useSmoothText(target: string): string {
  const [shown, setShown] = useState(target);
  const shownRef = useRef(target);
  useEffect(() => {
    if (!target.startsWith(shownRef.current) || reducedMotion() || typeof requestAnimationFrame !== "function") {
      shownRef.current = target;
      setShown(target);
      return;
    }
    let frame = 0;
    let last = performance.now();
    const step = (now: number) => {
      const behind = target.length - shownRef.current.length;
      if (behind <= 0) return;
      const elapsed = Math.min(64, now - last);
      last = now;
      // About 60 characters a second at minimum; a big backlog drains within ~300ms.
      const advance = Math.max(1, Math.round(Math.max(0.06 * elapsed, behind * elapsed / 300)));
      shownRef.current = target.slice(0, shownRef.current.length + advance);
      setShown(shownRef.current);
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target]);
  return shown;
}

/// The orange character with its face replaced by two eyes that glance around and blink,
/// the Telegram-style "typing" mark for Arca while a turn runs.
export function TypingEyes({ size = 34 }: { size?: number }) {
  return (
    <span className="typing-eyes" style={{ width: size, height: size }} aria-hidden="true">
      <img src={characterBody} alt="" draggable={false} />
      <span className="typing-eye typing-eye--left" />
      <span className="typing-eye typing-eye--right" />
    </span>
  );
}

function clock(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/// The working row under a turn in flight: moving eyes, dots and elapsed time. Stop is the
/// composer's Send button, which turns into Stop while a turn runs (T3).
export function WorkingRow({ since }: { since: string }) {
  const { t } = useLanguage();
  const start = new Date(since).getTime();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => pollWhileVisible(() => setNow(Date.now()), 1000, false), []);
  return (
    <div className="working-row" role="status" aria-live="polite">
      <TypingEyes />
      <span className="typing-bubble" aria-hidden="true"><i /><i /><i /></span>
      <span className="working-label">{t("chatWorking")}</span>
      <time className="working-clock">{clock(now - start)}</time>
    </div>
  );
}
