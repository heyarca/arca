import { useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { ArcaPet } from "./ArcaPet";
import { litShare } from "../data/progress";

// The world the Arca lives in: a quiet, overgrown city after the end, drawn as SVG so it costs
// nothing to keep open. The skyline is generated from a seed (the owner), so every Arca gets its own
// city. Levels repair it: grass (2), far-city lights (3), the windmill (4), vines and flowers (5),
// the signal tower (6), then more windows light up. Motion is compositor-only (transform/opacity),
// pauses when the window is hidden or the scene is scrolled away, and stops under reduced motion.

const W = 1200;
const H = 420;

export function random(seed: string) {
  let h = 2166136261;
  for (const c of seed) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return () => {
    h = (h + 0x6d2b79f5) | 0;
    let t = Math.imul(h ^ (h >>> 15), 1 | h);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const frontY = (x: number) => 368 + 8 * Math.sin(x / 170) + 4 * Math.sin(x / 63 + 1);
const backY = (x: number) => 330 + 7 * Math.sin(x / 210 + 2) + 4 * Math.sin(x / 90);
function ground(y: (x: number) => number) {
  let d = `M0 ${y(0).toFixed(1)}`;
  for (let x = 20; x <= W; x += 20) d += ` L${x} ${y(x).toFixed(1)}`;
  return `${d} V${H} H0 Z`;
}

type Tower = { points: string; windows: { x: number; y: number; rank: number }[] };
function skyline(next: () => number, base: number, minH: number, maxH: number, withWindows: boolean): Tower[] {
  const towers: Tower[] = [];
  let x = -30;
  while (x < W + 30) {
    const w = 36 + next() * 58;
    const h = minH + next() * (maxH - minH);
    const top = base - h;
    const broken = next() < 0.65;
    const drop = broken ? 14 + next() * 40 : 0;
    const notch = 0.35 + next() * 0.3;
    const points = broken
      ? [[x, base], [x, top], [x + w * notch, top + 6], [x + w * (notch + 0.12), top + drop * 0.6], [x + w, top + drop], [x + w, base]]
      : [[x, base], [x, top], [x + w, top], [x + w, base]];
    const windows: Tower["windows"] = [];
    if (withWindows) {
      for (let wy = top + 16; wy < base - 14; wy += 13) {
        for (let wx = x + 7; wx < x + w - 8; wx += 10) {
          // Broken floors near the top stay dark; some windows are simply gone.
          if (wy < top + drop + 8 && wx > x + w * notch) continue;
          if (next() < 0.32) continue;
          windows.push({ x: wx, y: wy, rank: next() });
        }
      }
    }
    towers.push({ points: points.map(([a, b]) => `${a!.toFixed(1)},${b!.toFixed(1)}`).join(" "), windows });
    x += w + 4 + next() * 16;
  }
  return towers;
}

function useWorld(seed: string) {
  return useMemo(() => {
    const next = random(seed || "arca");
    const far = skyline(next, 304, 60, 150, false);
    const city = skyline(next, 322, 90, 220, true);
    const stars = Array.from({ length: 46 }, () => ({ x: next() * W, y: next() * 170, r: 0.6 + next() * 1.1, twinkle: next() < 0.25 }));
    const tufts = Array.from({ length: 34 }, (_, i) => {
      const x = 20 + (i / 34) * (W - 40) + (next() - 0.5) * 24;
      return { x, y: frontY(x) + 2, s: 0.7 + next() * 0.7, flower: next() < 0.55 };
    }).filter(({ x }) => x < 540 || x > 660); // keep the Arca's spot clear
    const rubble = Array.from({ length: 9 }, () => {
      const x = next() * W;
      const w = 10 + next() * 26;
      return { x, y: backY(x) + 2, w, h: 4 + next() * 9, tilt: (next() - 0.5) * 24 };
    });
    const motes = Array.from({ length: 11 }, (_, i) => ({ x: 80 + next() * (W - 160), y: 150 + next() * 200, r: 1.2 + next() * 1.6, delay: -i * 1.7, dur: 14 + next() * 10 }));
    return { far, city, stars, tufts, rubble, motes };
  }, [seed]);
}

/** Paused while the page is hidden or the scene is off screen. */
export function usePaused(target: React.RefObject<Element | null>) {
  const [hidden, setHidden] = useState(() => typeof document !== "undefined" && document.visibilityState === "hidden");
  const [away, setAway] = useState(false);
  useEffect(() => {
    const update = () => setHidden(document.visibilityState === "hidden");
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
  useEffect(() => {
    const node = target.current;
    if (!node || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => setAway(!entry?.isIntersecting));
    observer.observe(node);
    return () => observer.disconnect();
  }, [target]);
  return hidden || away;
}

export function WorldScene({ level, seed, label, children, onPaused }: {
  level: number; seed: string; label: string;
  /** The department floor, drawn over the city. Without it my Arca stands alone in the middle. */
  children?: React.ReactNode;
  /** Reports when the scene is hidden or scrolled away, so the floor can stop reading. */
  onPaused?: (paused: boolean) => void;
}) {
  const world = useWorld(seed);
  const root = useRef<HTMLDivElement>(null);
  const paused = usePaused(root);
  useEffect(() => onPaused?.(paused), [paused, onPaused]);
  // The world wakes up on open: grass grows and lights fade in from the first frame.
  const [awake, setAwake] = useState(false);
  useEffect(() => { const id = requestAnimationFrame(() => setAwake(true)); return () => cancelAnimationFrame(id); }, []);
  const frame = useRef(0);
  const share = litShare(level);
  const on = (minimum: number) => (awake && level >= minimum) || undefined;
  function move(event: React.PointerEvent<HTMLDivElement>) {
    const node = root.current;
    if (!node || frame.current || (typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches)) return;
    const { clientX, clientY } = event;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const box = node.getBoundingClientRect();
      node.style.setProperty("--px", (((clientX - box.left) / box.width) * 2 - 1).toFixed(3));
      node.style.setProperty("--py", (((clientY - box.top) / box.height) * 2 - 1).toFixed(3));
    });
  }
  function leave() {
    if (frame.current) { cancelAnimationFrame(frame.current); frame.current = 0; }
    root.current?.style.setProperty("--px", "0");
    root.current?.style.setProperty("--py", "0");
  }
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  const depth = (value: number) => ({ "--depth": value }) as CSSProperties;
  return (
    <div ref={root} className="world-scene" data-paused={paused || undefined} data-awake={awake || undefined}
      data-floor={children ? "" : undefined} data-grass={on(2)} onPointerMove={move} onPointerLeave={leave}>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="xMidYMax slice" role="img" aria-label={label}>
        <defs>
          <linearGradient id="w-sky" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="var(--w-sky1)" /><stop offset=".55" stopColor="var(--w-sky2)" /><stop offset="1" stopColor="var(--w-sky3)" />
          </linearGradient>
          <radialGradient id="w-sun"><stop offset="0" stopColor="var(--w-sun)" stopOpacity=".95" /><stop offset=".22" stopColor="var(--w-sun)" stopOpacity=".7" /><stop offset="1" stopColor="var(--w-sun)" stopOpacity="0" /></radialGradient>
          <radialGradient id="w-haze"><stop offset="0" stopColor="var(--w-haze)" stopOpacity=".55" /><stop offset="1" stopColor="var(--w-haze)" stopOpacity="0" /></radialGradient>
          <radialGradient id="w-glow"><stop offset="0" stopColor="var(--w-light)" stopOpacity=".55" /><stop offset="1" stopColor="var(--w-light)" stopOpacity="0" /></radialGradient>
        </defs>
        <rect width={W} height={H} fill="url(#w-sky)" />
        <g className="w-stars">{world.stars.map((s, i) => <circle key={i} cx={s.x} cy={s.y} r={s.r} className={s.twinkle ? "w-twinkle" : undefined} style={{ animationDelay: `${-i * 0.37}s` }} />)}</g>
        <circle cx="868" cy="132" r="150" fill="url(#w-sun)" />
        <g className="w-layer w-drift" style={depth(2)}>
          <ellipse cx="300" cy="200" rx="360" ry="34" fill="url(#w-haze)" />
          <ellipse cx="930" cy="236" rx="420" ry="30" fill="url(#w-haze)" />
        </g>
        <g className="w-layer" style={depth(4)} fill="var(--w-far2)">
          {world.far.map((t, i) => <polygon key={i} points={t.points} />)}
        </g>
        <g className="w-layer" style={depth(8)}>
          <g fill="var(--w-far)">{world.city.map((t, i) => <polygon key={i} points={t.points} />)}</g>
          <g className="w-windows" fill="var(--w-light)">{world.city.flatMap((t, i) => t.windows.map((w, j) => (
            <rect key={`${i}-${j}`} x={w.x} y={w.y} width="3.4" height="5.2" rx=".6" data-on={(awake && w.rank < share) || undefined}
              style={{ transitionDelay: `${Math.round(w.rank * 900)}ms` }} />
          )))}</g>
        </g>
        <g className="w-layer" style={depth(14)}>
          <path d={ground(backY)} fill="var(--w-ground)" className="w-ground" />
          {/* The broken overpass. */}
          <g fill="var(--w-mid)">
            <path d="M-10 262 H486 L500 270 L492 274 L506 281 H-10 Z" />
            <rect x="70" y="280" width="16" height="62" rx="2" /><rect x="214" y="280" width="16" height="58" rx="2" /><rect x="358" y="280" width="16" height="56" rx="2" />
            <path d="M-10 256 H470" stroke="var(--w-mid)" strokeWidth="2.4" fill="none" />
            {[20, 80, 140, 200, 260, 320, 380, 440].map((x) => <rect key={x} x={x} y="256" width="2.4" height="7" />)}
            {/* The leaning tower. */}
            <path d="M944 340 L962 168 L976 160 L990 176 L1004 166 L1012 182 L1000 340 Z" />
          </g>
          <g fill="var(--w-far)">{[958, 970, 982, 994].flatMap((x) => [200, 222, 244, 266, 288].map((y) => (
            <rect key={`${x}-${y}`} x={x + (340 - y) * 0.06} y={y} width="4" height="7" rx=".8" opacity=".55" />)))}</g>
          {/* Vines and flowers on the ruins. */}
          <g className="w-vines" data-on={on(5)} fill="none" stroke="var(--w-leaf)" strokeWidth="2.6" strokeLinecap="round">
            <path pathLength={1} d="M118 281 q8 16 -2 30 q-8 12 4 26" /><path pathLength={1} d="M262 281 q-7 14 3 26 q6 10 -3 20" />
            <path pathLength={1} d="M406 281 q9 18 -1 34" /><path pathLength={1} d="M470 263 q10 20 -2 40 q-8 14 4 30" />
            <path pathLength={1} d="M1004 190 q12 26 -2 52 q-10 20 6 44" /><path pathLength={1} d="M962 210 q-10 22 2 44" />
          </g>
          <g className="w-blooms" data-on={on(5)} fill="var(--w-petal)">
            {[[116, 312], [124, 336], [262, 306], [404, 312], [468, 302], [474, 330], [1000, 240], [1008, 284], [960, 252]].map(([x, y], i) =>
              <circle key={i} cx={x} cy={y} r="3.4" style={{ transitionDelay: `${300 + i * 60}ms` }} />)}
          </g>
          {world.rubble.map((r, i) => <rect key={i} x={r.x} y={r.y - r.h} width={r.w} height={r.h} rx="1.5" fill="var(--w-mid)"
            transform={`rotate(${r.tilt.toFixed(1)} ${(r.x + r.w / 2).toFixed(1)} ${r.y.toFixed(1)})`} />)}
          {/* The windmill: one broken blade until level 4, then three that turn. */}
          <g stroke="var(--w-mid)" strokeWidth="3" strokeLinecap="round" fill="none">
            <path d="M776 336 L786 236 L796 336 M780 296 H792 M778 318 H794" />
          </g>
          <g transform="translate(786 232)">
            {level >= 4 ? <g className="w-blades">
              <circle r="52" fill="none" />
              {[0, 120, 240].map((a) => <path key={a} transform={`rotate(${a})`} d="M0 0 L-4 -10 L-2 -48 L4 -46 L4 -10 Z" fill="var(--w-mid)" />)}
            </g> : <path transform="rotate(148)" d="M0 0 L-4 -10 L-2 -40 L4 -38 L4 -10 Z" fill="var(--w-mid)" />}
            <circle r="4.5" fill="var(--w-mid)" />
          </g>
          {/* The signal tower: dark until level 6. */}
          <g stroke="var(--w-mid)" strokeWidth="2.4" fill="none" strokeLinecap="round">
            <path d="M1086 338 L1100 196 L1114 338 M1090 300 L1110 300 M1093 262 L1107 262 M1096 228 L1104 228 M1090 300 L1107 262 M1110 300 L1093 262" />
          </g>
          <circle cx="1100" cy="190" r="24" fill="url(#w-glow)" className="w-signal-glow" data-on={on(6)} />
          <circle cx="1100" cy="190" r="4" className="w-signal" data-on={on(6)} />
        </g>
        <g className="w-layer" style={depth(22)}>
          <path d={ground(frontY)} fill="var(--w-ground2)" className="w-ground" />
          {/* The shelter: a tarp on two poles, with a lantern once the lights come back. */}
          <g transform="translate(452 0)">
            <path d="M0 368 L44 300 L88 366" stroke="var(--w-pole)" strokeWidth="3.2" strokeLinecap="round" fill="none" />
            <path d="M6 366 L44 304 L96 360 Q52 352 6 366 Z" fill="var(--w-cloth)" />
            <path d="M44 304 L56 362" stroke="var(--w-pole)" strokeWidth="1.6" opacity=".5" />
            <circle cx="64" cy="331" r="16" fill="url(#w-glow)" className="w-lantern-glow" data-on={on(3)} />
            <path d="M64 312 V324" stroke="var(--w-pole)" strokeWidth="1.4" />
            <rect x="59.5" y="324" width="9" height="12" rx="2.5" className="w-lantern" data-on={on(3)} />
          </g>
          <g className="w-tufts" data-on={on(2)} fill="none" stroke="var(--w-leaf)" strokeWidth="2.2" strokeLinecap="round">
            {world.tufts.map((t, i) => <g key={i} transform={`translate(${t.x.toFixed(1)} ${t.y.toFixed(1)}) scale(${t.s.toFixed(2)})`}>
              <g className="w-tuft" style={{ transitionDelay: `${i * 28}ms` }}>
                <path d="M0 0 Q-3 -9 -8 -14 M0 0 Q1 -12 1 -20 M0 0 Q4 -8 9 -12" />
                {t.flower && <circle className="w-flower" cx="1" cy="-21" r="3" fill="var(--w-petal)" stroke="none" data-on={on(5)} />}
              </g>
            </g>)}
          </g>
          {!children && <foreignObject x="534" y="244" width="132" height="132" className="w-pet">
            <div className="world-pet"><ArcaPet size="hero" mood="idle" /></div>
          </foreignObject>}
          <g className="w-motes" fill="var(--w-mote)">{world.motes.map((m, i) => <circle key={i} cx={m.x} cy={m.y} r={m.r}
            style={{ animationDelay: `${m.delay}s`, animationDuration: `${m.dur.toFixed(1)}s` }} />)}</g>
        </g>
      </svg>
      {children}
    </div>
  );
}
