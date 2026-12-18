import { useEffect, useState } from "react";

/** True when the system or Arca's own Reduce motion setting asks for stillness. */
export function prefersReducedMotion(): boolean {
  if (document.documentElement.dataset.motion === "reduced") return true;
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(prefersReducedMotion);
  useEffect(() => {
    const query = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
    const update = () => setReduced(prefersReducedMotion());
    query?.addEventListener?.("change", update);
    const watch = new MutationObserver(update);
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-motion"] });
    return () => { query?.removeEventListener?.("change", update); watch.disconnect(); };
  }, []);
  return reduced;
}

/** A number that counts up to `target` once `active`; with reduced motion it is the target at once. */
export function useCountUp(target: number, active: boolean, ms = 1000): number {
  const reduced = useReducedMotion();
  const [value, setValue] = useState(reduced || !active ? (reduced ? target : 0) : 0);
  useEffect(() => {
    if (reduced) { setValue(target); return; }
    if (!active) { setValue(0); return; }
    let frame = 0;
    const began = performance.now();
    const step = (time: number) => {
      const t = Math.min(1, (time - began) / ms);
      setValue(Math.round(target * (1 - (1 - t) ** 3)));
      if (t < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target, active, reduced, ms]);
  return value;
}
