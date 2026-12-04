import { useRef, useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import { useLanguage } from "../strings/language";
import "../styles/library-split.css";

/** One stored list width for both Library tabs (Recordings and Wiki) on this Mac. */
export const LIBRARY_WIDTH_KEY = "arcaLibraryListWidth";
export const LIBRARY_DEFAULT_WIDTH = 300;
export const LIBRARY_MIN_WIDTH = 240;
export const LIBRARY_MAX_WIDTH = 560;
/** The reading pane never gets narrower than this while dragging. */
const MIN_DETAIL = 420;
const STEP = 16;

const copy = {
  en: { label: "Resize list", hint: "Drag or use the arrow keys. Double-click to reset." },
  ko: { label: "목록 너비 조절", hint: "끌거나 화살표 키로 조절해요. 두 번 클릭하면 처음 너비로 돌아가요." },
};

function readWidth() {
  try {
    const stored = Number(localStorage.getItem(LIBRARY_WIDTH_KEY));
    return stored >= LIBRARY_MIN_WIDTH && stored <= LIBRARY_MAX_WIDTH ? stored : LIBRARY_DEFAULT_WIDTH;
  } catch { return LIBRARY_DEFAULT_WIDTH; }
}

function save(width: number | null) {
  try {
    if (width === null) localStorage.removeItem(LIBRARY_WIDTH_KEY);
    else localStorage.setItem(LIBRARY_WIDTH_KEY, String(width));
  } catch { /* the width still applies this session */ }
}

/** Wraps a Library layout (`.swiftLib`) and sets its list column through `--list-width`. */
export function LibrarySplit({ children }: { children: ReactNode }) {
  const { lang } = useLanguage();
  const words = copy[lang];
  const [width, setWidth] = useState(readWidth);
  const [dragging, setDragging] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const drag = useRef<{ pointer: number; x: number; start: number; current: number } | null>(null);
  const max = () => {
    const room = root.current?.clientWidth ?? 0;
    return room > 0 ? Math.max(LIBRARY_MIN_WIDTH, Math.min(LIBRARY_MAX_WIDTH, room - MIN_DETAIL)) : LIBRARY_MAX_WIDTH;
  };
  const clamp = (value: number) => Math.round(Math.max(LIBRARY_MIN_WIDTH, Math.min(max(), value)));
  function reset() {
    setWidth(LIBRARY_DEFAULT_WIDTH);
    save(null);
  }
  function end(canceled: boolean) {
    const active = drag.current;
    if (!active) return;
    drag.current = null;
    setDragging(false);
    document.body.style.removeProperty("user-select");
    if (canceled) setWidth(active.start);
    else if (active.current !== active.start) save(active.current);
  }
  return (
    <div ref={root} className="library-split" data-dragging={dragging || undefined}
      style={{ "--list-width": `${width}px` } as CSSProperties}>
      {children}
      <div role="separator" aria-orientation="vertical" aria-label={words.label} title={words.hint}
        aria-valuemin={LIBRARY_MIN_WIDTH} aria-valuemax={LIBRARY_MAX_WIDTH} aria-valuenow={width}
        tabIndex={0} className="library-split-handle"
        onPointerDown={(event) => {
          if (event.button !== 0 || drag.current) return;
          event.preventDefault();
          drag.current = { pointer: event.pointerId, x: event.clientX, start: width, current: width };
          setDragging(true);
          document.body.style.userSelect = "none";
          event.currentTarget.setPointerCapture?.(event.pointerId);
        }}
        onPointerMove={(event) => {
          const active = drag.current;
          if (active?.pointer !== event.pointerId) return;
          active.current = clamp(active.start + event.clientX - active.x);
          setWidth(active.current);
        }}
        onPointerUp={(event) => { if (drag.current?.pointer === event.pointerId) end(false); }}
        onPointerCancel={() => end(true)}
        onDoubleClick={reset}
        onKeyDown={(event) => {
          const step = event.shiftKey ? STEP * 4 : STEP;
          const next = event.key === "ArrowLeft" ? width - step : event.key === "ArrowRight" ? width + step
            : event.key === "Home" ? LIBRARY_MIN_WIDTH : event.key === "End" ? max() : null;
          if (event.key === "Enter") { event.preventDefault(); reset(); return; }
          if (next === null) return;
          event.preventDefault();
          const value = clamp(next);
          setWidth(value);
          save(value);
        }} />
    </div>
  );
}
