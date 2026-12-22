import { pollWhileVisible } from "../data/visiblePolling";
import { useEffect, useRef, useState } from "react";
import { ArcaPet } from "./ArcaPet";
import { useLanguage } from "../strings/language";
import "../styles/chat-motion.css";

function reducedMotion() {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/// Streamed text revealed at a steady pace: chunks from the provider arrive in bursts, the
/// reveal catches up in proportion to how far behind it is, so text flows instead of jumping.
/// Reduced motion shows the text as it arrives.
export function useSmoothText(target: string, messageId?: string): string {
  const shownRef = useRef({ messageId, text: target });
  const [shown, setShown] = useState(shownRef.current);
  useEffect(() => {
    if (messageId !== shownRef.current.messageId || !target.startsWith(shownRef.current.text) || reducedMotion() || typeof requestAnimationFrame !== "function") {
      shownRef.current = { messageId, text: target };
      setShown(shownRef.current);
      return;
    }
    let frame = 0;
    let last = performance.now();
    const step = (now: number) => {
      const behind = target.length - shownRef.current.text.length;
      if (behind <= 0) return;
      const elapsed = Math.min(64, now - last);
      last = now;
      // About 60 characters a second at minimum; a big backlog drains within ~300ms.
      const advance = Math.max(1, Math.round(Math.max(0.06 * elapsed, behind * elapsed / 300)));
      shownRef.current = { messageId, text: target.slice(0, shownRef.current.text.length + advance) };
      setShown(shownRef.current);
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target, messageId]);
  return shown.messageId === messageId ? shown.text : target;
}

/// The selected character with eyes that glance around and blink while a turn runs.
export function TypingEyes({ size = 34 }: { size?: number }) {
  return (
    <span className="typing-eyes" style={{ width: size, height: size }} aria-hidden="true">
      <ArcaPet size="nav" typing />
    </span>
  );
}

/** Elapsed time: `4:07`, or `1:04:07` from an hour on. */
export function clock(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(seconds / 3600), minutes = Math.floor(seconds / 60) % 60;
  const two = (n: number) => String(n).padStart(2, "0");
  return hours ? `${hours}:${two(minutes)}:${two(seconds % 60)}` : `${minutes}:${two(seconds % 60)}`;
}

/** The time now, read again every `everyMs` while the window is visible. */
export function useNow(everyMs: number) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => pollWhileVisible(() => setNow(Date.now()), everyMs, false), [everyMs]);
  return now;
}

/// The working row under a turn in flight: moving eyes, dots and elapsed time.
/// Stop task stays in the composer status row above the writing field.
export function WorkingRow({ since }: { since: string }) {
  const { t } = useLanguage();
  const start = new Date(since).getTime();
  const now = useNow(1000);
  return (
    <div className="working-row" role="status" aria-live="polite">
      <TypingEyes />
      <span className="typing-bubble" aria-hidden="true"><i /><i /><i /></span>
      <span className="working-label">{t("chatWorking")}</span>
      <time className="working-clock">{clock(now - start)}</time>
    </div>
  );
}
