import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent, ReactNode } from "react";
import { useLanguage } from "../../strings/language";

const KEY = "arcaActionsSplit";
const MIN = 0.28;
const MAX = 0.72;
/** Side by side from this container width; stacked below. */
export const WIDE_FROM = 860;

export function clampRatio(value: number): number {
  return Number.isFinite(value) ? Math.min(MAX, Math.max(MIN, value)) : 0.5;
}
function readRatio(): number {
  try { const stored = Number(localStorage.getItem(KEY)); return stored > 0 ? clampRatio(stored) : 0.5; } catch { return 0.5; }
}

/** Two panes with a draggable divider: left/right on a wide window, top/bottom on a narrow one. The share is remembered. */
export function SplitPane({ first, second }: { first: ReactNode; second: ReactNode }) {
  const { t } = useLanguage();
  const box = useRef<HTMLDivElement>(null);
  const [ratio, setRatio] = useState(readRatio);
  const [wide, setWide] = useState(true);
  useEffect(() => {
    const node = box.current;
    if (!node) return;
    const measure = () => { const width = node.getBoundingClientRect().width; setWide(width === 0 || width >= WIDE_FROM); };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(node);
    return () => watch.disconnect();
  }, []);
  const save = useCallback((next: number) => {
    setRatio(next);
    try { localStorage.setItem(KEY, String(Math.round(next * 1000) / 1000)); } catch { /* per-viewer convenience only */ }
  }, []);
  const drag = (event: ReactPointerEvent<HTMLDivElement>) => {
    const node = box.current;
    if (!node) return;
    event.preventDefault();
    const rect = node.getBoundingClientRect();
    const target = event.currentTarget;
    target.setPointerCapture?.(event.pointerId);
    const move = (e: PointerEvent) => save(clampRatio(wide ? (e.clientX - rect.left) / rect.width : (e.clientY - rect.top) / rect.height));
    const stop = () => { target.removeEventListener("pointermove", move); target.removeEventListener("pointerup", stop); target.removeEventListener("pointercancel", stop); };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", stop);
    target.addEventListener("pointercancel", stop);
  };
  const key = (event: ReactKeyboardEvent) => {
    const back = wide ? "ArrowLeft" : "ArrowUp";
    const forward = wide ? "ArrowRight" : "ArrowDown";
    if (event.key === back) { event.preventDefault(); save(clampRatio(ratio - 0.04)); }
    else if (event.key === forward) { event.preventDefault(); save(clampRatio(ratio + 0.04)); }
    else if (event.key === "Home") { event.preventDefault(); save(MIN); }
    else if (event.key === "End") { event.preventDefault(); save(MAX); }
    else if (event.key === "Enter") { event.preventDefault(); save(0.5); }
  };
  return (
    <div ref={box} className="actions-split" data-wide={wide || undefined} style={{ "--split": `${ratio * 100}%` } as React.CSSProperties}>
      <section className="actions-half actions-half--todos">{first}</section>
      <div className="actions-divider" role="separator" tabIndex={0} aria-orientation={wide ? "vertical" : "horizontal"}
        aria-label={t("actionsSplitLabel")} aria-valuemin={Math.round(MIN * 100)} aria-valuemax={Math.round(MAX * 100)} aria-valuenow={Math.round(ratio * 100)}
        onPointerDown={drag} onKeyDown={key} onDoubleClick={() => save(0.5)}><span /></div>
      <section className="actions-half actions-half--insights">{second}</section>
    </div>
  );
}
