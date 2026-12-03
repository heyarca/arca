import { useEffect, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { useLanguage } from "../strings/language";

const STORAGE_KEY = "arcaSidebarWidth";
const HIDDEN_KEY = "arcaSidebarHidden";
const DEFAULT_WIDTH = 272;
const MIN_WIDTH = 200;
const MAX_WIDTH = 420;
const MIN_WORKSPACE = 900;
const RAIL_BREAKPOINT = 1100;
const KEY_STEP = 10;

type Drag = { pointerId: number; startX: number; startWidth: number; startPreferredWidth: number; currentWidth: number; priorSelection: string };

function clamp(value: number, max: number) { return Math.max(MIN_WIDTH, Math.min(value, max)); }
function readWidth() {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    const parsed = stored === null ? DEFAULT_WIDTH : Number(stored);
    return Number.isFinite(parsed) ? clamp(parsed, MAX_WIDTH) : DEFAULT_WIDTH;
  } catch { return DEFAULT_WIDTH; }
}

function readHidden() {
  try { return localStorage.getItem(HIDDEN_KEY) === "1"; } catch { return false; }
}

export function useSidebarResize() {
  const [hidden, setHidden] = useState(readHidden);
  const toggleHidden = () => setHidden((current) => {
    try { localStorage.setItem(HIDDEN_KEY, current ? "0" : "1"); } catch { /* applies this session only */ }
    return !current;
  });
  const [preferredWidth, setPreferredWidth] = useState(readWidth);
  const [viewportWidth, setViewportWidth] = useState(() => window.innerWidth);
  const widthRef = useRef(preferredWidth);
  const drag = useRef<Drag | null>(null);
  const grip = useRef<HTMLDivElement>(null);
  const collapsed = viewportWidth <= RAIL_BREAKPOINT;
  const max = Math.max(MIN_WIDTH, Math.min(MAX_WIDTH, viewportWidth - MIN_WORKSPACE));
  const width = clamp(preferredWidth, max);

  useEffect(() => {
    const resize = () => setViewportWidth(window.innerWidth);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  useEffect(() => {
    if (!collapsed || !drag.current) return;
    const active = drag.current;
    drag.current = null;
    document.body.style.userSelect = active.priorSelection;
    widthRef.current = active.startPreferredWidth;
    setPreferredWidth(active.startPreferredWidth);
  }, [collapsed]);
  useEffect(() => () => {
    const active = drag.current;
    if (!active) return;
    document.body.style.userSelect = active.priorSelection;
    if (grip.current?.hasPointerCapture?.(active.pointerId)) grip.current.releasePointerCapture(active.pointerId);
  }, []);

  function update(next: number) {
    const value = clamp(Math.round(next), max);
    widthRef.current = value;
    setPreferredWidth(value);
    return value;
  }
  function save() {
    try { localStorage.setItem(STORAGE_KEY, String(widthRef.current)); } catch { /* layout still works this session */ }
  }
  function finish(event: ReactPointerEvent<HTMLDivElement>, canceled = false) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    drag.current = null;
    document.body.style.userSelect = active.priorSelection;
    if (event.currentTarget.hasPointerCapture?.(active.pointerId)) event.currentTarget.releasePointerCapture(active.pointerId);
    if (canceled || active.currentWidth === active.startWidth) {
      widthRef.current = active.startPreferredWidth;
      setPreferredWidth(active.startPreferredWidth);
    } else save();
  }
  function reset() {
    widthRef.current = DEFAULT_WIDTH;
    setPreferredWidth(DEFAULT_WIDTH);
    try { localStorage.removeItem(STORAGE_KEY); } catch { /* layout still works this session */ }
  }
  const { t } = useLanguage();
  return {
    width, collapsed, hidden, toggleHidden,
    separator: !collapsed && !hidden && <div ref={grip} role="separator" aria-label={t("sidebarResizeLabel")} aria-orientation="vertical"
      aria-valuemin={MIN_WIDTH} aria-valuemax={max} aria-valuenow={width}
      title={t("sidebarResizeHint")}
      tabIndex={0} className="sidebar-resize-handle"
      onPointerDown={(event) => {
        if (event.button !== 0 || drag.current) return;
        event.preventDefault();
        drag.current = { pointerId: event.pointerId, startX: event.clientX, startWidth: width,
          startPreferredWidth: preferredWidth, currentWidth: width, priorSelection: document.body.style.userSelect };
        document.body.style.userSelect = "none";
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        const active = drag.current;
        if (active?.pointerId === event.pointerId) active.currentWidth = update(active.startWidth + event.clientX - active.startX);
      }}
      onPointerUp={(event) => finish(event)}
      onPointerCancel={(event) => finish(event, true)}
      onLostPointerCapture={(event) => finish(event, true)}
      onDoubleClick={reset}
      onKeyDown={(event) => {
        if (event.key === "Enter") { event.preventDefault(); reset(); return; }
        let next: number;
        switch (event.key) {
          case "ArrowLeft": next = width - KEY_STEP; break;
          case "ArrowRight": next = width + KEY_STEP; break;
          case "Home": next = MIN_WIDTH; break;
          case "End": next = max; break;
          default: return;
        }
        event.preventDefault();
        update(next);
        save();
      }} />,
  };
}
