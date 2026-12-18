import { useEffect, useMemo, useRef } from "react";
import type { CSSProperties } from "react";
import { detectHemisphere, particlesFor, resolveSeason, useSeasonal } from "../data/season";
import { useReducedMotion } from "../data/motion";
import "../styles/seasonal.css";

/**
 * A quiet seasonal touch on the composer: a thin decoration along its top edge and a few slow
 * particles above it. Mount it inside `.composer`. It is decoration only: aria-hidden, no pointer
 * events, nothing on a JS timer. With Reduce motion only the static edge stays; the particles' CSS
 * animations pause while the window is hidden or the composer is off screen.
 */
export function SeasonalEdge() {
  const { prefs } = useSeasonal();
  const reduced = useReducedMotion();
  const root = useRef<HTMLDivElement>(null);
  const hemisphere = useMemo(detectHemisphere, []);
  const season = resolveSeason(prefs, new Date(), hemisphere);
  const moving = prefs.on && !reduced;

  useEffect(() => {
    const el = root.current;
    if (!el || !moving) return;
    let hidden = document.hidden;
    let offscreen = false;
    const sync = () => { el.dataset.paused = String(hidden || offscreen); };
    const onVisibility = () => { hidden = document.hidden; sync(); };
    const watch = typeof IntersectionObserver === "function"
      ? new IntersectionObserver(entries => { offscreen = !entries[entries.length - 1]!.isIntersecting; sync(); }) : null;
    document.addEventListener("visibilitychange", onVisibility);
    watch?.observe(el);
    sync();
    return () => { document.removeEventListener("visibilitychange", onVisibility); watch?.disconnect(); };
  }, [moving]);

  const particles = useMemo(() => particlesFor(season), [season]);
  if (!prefs.on) return null;
  return <div ref={root} className="seasonal" data-season={season} data-motion={moving ? "on" : "still"} aria-hidden="true">
    {moving && <div className="seasonal-sky">
      {particles.map((p, i) => <i key={season + i} className={`sx-${p.kind}`} data-tone={p.tone}
        style={{ "--x": `${p.x.toFixed(1)}%`, "--d": `${p.dur.toFixed(1)}s`, "--l": `${p.delay.toFixed(1)}s`, "--s": `${p.size.toFixed(1)}px`, "--dx": `${p.dx.toFixed(0)}px`, "--o": p.o.toFixed(2) } as CSSProperties} />)}
    </div>}
    <div className="seasonal-rim" />
    <div className="seasonal-corners" />
  </div>;
}
