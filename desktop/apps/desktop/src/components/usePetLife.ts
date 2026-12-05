import { useEffect, useRef } from "react";
import type { MouseEvent, PointerEvent } from "react";
import { createPetSpring, type PetSpring } from "./petSpring";
import { subscribePetActivity, type PetActivity } from "./petActivity";
import { detectStroke, isTapBurst, STROKE_WINDOW_MS, trimSamples, type StrokeSample } from "./petStroke";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

type Reaction = "pressed" | "bounce" | "happy" | "purr" | "giggle" | "dizzy";
type Point = { x: number; y: number };
type Stroke = {
  pointerId: number;
  box: DOMRect;
  start: Point;
  last: Point;
  samples: StrokeSample[];
  lastMove: number;
  rubTime: number;
  fastTime: number;
  reacted: boolean;
  celebrated: boolean;
};

const HOLD_MS = 450;
const HAPPY_MS = 900;
const DIZZY_MS = 1_500;
const HEART_GAP_MS = 380;
const MAX_HEARTS = 6;

const HOP_MS = 680;
const randomDelay = (min: number, max: number) => min + Math.random() * (max - min);
const unit = (value: number) => Math.max(-1, Math.min(1, value));

export function usePetLife({ live, idle, typing, fullSize }: {
  live: boolean; idle: boolean; typing: boolean; fullSize: boolean;
}) {
  const root = useRef<HTMLSpanElement>(null);
  const face = useRef<HTMLSpanElement>(null);
  const body = useRef<HTMLSpanElement>(null);
  const leftEar = useRef<HTMLSpanElement>(null);
  const rightEar = useRef<HTMLSpanElement>(null);
  const spring = useRef<PetSpring | null>(null);
  const reduced = useRef(false);
  const hop = useRef<(() => void) | null>(null);
  const stroke = useRef<Stroke | null>(null);
  const holdTimer = useRef(0);
  const reactionTimer = useRef(0);
  const skipClick = useRef(false);
  const hearts = useRef<HTMLSpanElement>(null);
  const lastHeart = useRef(0);
  const taps = useRef<number[]>([]);
  const dizzyUntil = useRef(0);
  const hover = useRef<{ samples: StrokeSample[]; last: Point; at: number }>({ samples: [], last: { x: 0, y: 0 }, at: 0 });
  const hoverTimer = useRef(0);

  useEffect(() => {
    const element = root.current;
    if (!live || !element || typeof IntersectionObserver === "undefined") return;
    const pet = element;
    const motion = fullSize && body.current ? createPetSpring(body.current, leftEar.current, rightEar.current) : null;
    spring.current = motion;
    let blinkTimer = 0;
    let hopTimer = 0;
    let breathTimer = 0;
    let active = false;
    let visible = false;
    const reduce = window.matchMedia?.(REDUCED_MOTION);
    reduced.current = reduce?.matches ?? false;

    function performHop() {
      if (!active || !fullSize || reduced.current) return;
      window.clearTimeout(hopTimer);
      delete pet.dataset.breath;
      pet.dataset.hop = "true";
      hopTimer = window.setTimeout(() => {
        delete pet.dataset.hop;
        scheduleHop();
      }, HOP_MS);
    }
    hop.current = performHop;

    function scheduleBlink() {
      blinkTimer = window.setTimeout(() => {
        const blink = Math.random() < .18 ? "double" : "single";
        pet.dataset.blink = blink;
        blinkTimer = window.setTimeout(() => {
          delete pet.dataset.blink;
          scheduleBlink();
        }, blink === "double" ? 390 : 170);
      }, randomDelay(2_000, 6_000));
    }

    function scheduleHop() {
      if (!idle || !fullSize || reduced.current) return;
      hopTimer = window.setTimeout(() => {
        if (pet.dataset.reaction) scheduleHop();
        else performHop();
      }, randomDelay(20_000, 60_000));
    }

    function scheduleBreath() {
      if (!idle || !fullSize || reduced.current) return;
      breathTimer = window.setTimeout(() => {
        if (pet.dataset.reaction || pet.dataset.hop) {
          scheduleBreath();
          return;
        }
        pet.dataset.breath = "true";
        breathTimer = window.setTimeout(() => {
          delete pet.dataset.breath;
          scheduleBreath();
        }, 2_200);
      }, randomDelay(6_000, 11_000));
    }

    function stopBodyMotion() {
      window.clearTimeout(hopTimer);
      window.clearTimeout(breathTimer);
      delete pet.dataset.hop;
      delete pet.dataset.breath;
    }

    function stopIdle() {
      window.clearTimeout(blinkTimer);
      stopBodyMotion();
      delete pet.dataset.blink;
    }

    function update({ phase, pointer }: PetActivity) {
      const state = visible ? phase : "paused";
      const changed = pet.dataset.life !== state;
      if (changed) pet.dataset.life = state;
      const awake = state === "awake";
      if (awake !== active) {
        active = awake;
        if (awake && !typing) {
          scheduleBlink();
          scheduleHop();
          scheduleBreath();
        } else stopIdle();
      }
      if (changed && state === "paused") {
        window.clearTimeout(holdTimer.current);
        window.clearTimeout(reactionTimer.current);
        const pointerId = stroke.current?.pointerId;
        stroke.current = null;
          hearts.current?.replaceChildren();
        if (pointerId !== undefined && pet.hasPointerCapture(pointerId)) pet.releasePointerCapture(pointerId);
        skipClick.current = false;
        delete pet.dataset.reaction;
        motion?.reset();
      }
      const eyes = face.current;
      if (!eyes) return;
      if (state === "paused" || state === "dozing" || !pointer) {
        eyes.style.removeProperty("--pet-look-x");
        eyes.style.removeProperty("--pet-look-y");
        return;
      }
      const box = pet.getBoundingClientRect();
      const x = unit((pointer.x - box.left - box.width / 2) / (box.width * 1.5));
      const y = unit((pointer.y - box.top - box.height / 2) / (box.height * 1.5));
      eyes.style.setProperty("--pet-look-x", `${(x * (reduced.current ? 2 : 3.5)).toFixed(1)}%`);
      eyes.style.setProperty("--pet-look-y", `${(y * (reduced.current ? 1.4 : 2.6)).toFixed(1)}%`);
    }

    let latest: PetActivity = { phase: "paused", pointer: null };
    const unsubscribe = subscribePetActivity((activity) => {
      latest = activity;
      if (visible) update(activity);
    });
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry?.isIntersecting ?? false;
      update(latest);
    });
    observer.observe(pet);
    function motionChange() {
      reduced.current = reduce?.matches ?? false;
      motion?.reset();
      stopBodyMotion();
      if (active && !typing) {
        scheduleHop();
        scheduleBreath();
      }
      update(latest);
    }
    reduce?.addEventListener("change", motionChange);
    return () => {
      unsubscribe();
      observer.disconnect();
      reduce?.removeEventListener("change", motionChange);
      stopIdle();
      window.clearTimeout(holdTimer.current);
      window.clearTimeout(reactionTimer.current);
      motion?.reset();
      spring.current = null;
      hop.current = null;
      stroke.current = null;
      taps.current = [];
      window.clearTimeout(hoverTimer.current);
      hover.current.samples = [];
      hearts.current?.replaceChildren();
      skipClick.current = false;
      delete pet.dataset.reaction;
    };
  }, [fullSize, live, idle, typing]);

  function react(next: Reaction, duration: number) {
    const pet = root.current;
    if (!pet) return;
    window.clearTimeout(reactionTimer.current);
    if (pet.dataset.reaction !== next) pet.dataset.reaction = next;
    reactionTimer.current = window.setTimeout(() => { delete pet.dataset.reaction; }, duration);
  }

  /** A small heart or sparkle that drifts up from where the hand is and removes itself. */
  function floatHeart(point: Point, box: DOMRect) {
    const layer = hearts.current;
    if (!layer || typeof layer.animate !== "function") return;
    while (layer.childElementCount >= MAX_HEARTS) layer.firstElementChild?.remove();
    const mark = document.createElement("span");
    const sparkle = Math.random() < .35;
    mark.textContent = sparkle ? "✦" : "♥";
    mark.className = sparkle ? "arca-pet-heart arca-pet-heart--sparkle" : "arca-pet-heart";
    const x = Math.max(.12, Math.min(.88, (point.x - box.left) / Math.max(1, box.width)));
    mark.style.left = `${(x * 100).toFixed(1)}%`;
    layer.append(mark);
    const drift = (Math.random() - .5) * 26;
    const rise = box.height * (.34 + Math.random() * .12);
    const float = mark.animate([
      { transform: "translate(-50%, 0) scale(.3)", opacity: 0 },
      { transform: `translate(calc(-50% + ${drift * .3}px), ${-rise * .25}px) scale(1.1)`, opacity: 1, offset: .22 },
      { transform: `translate(calc(-50% + ${drift}px), ${-rise}px) scale(.8)`, opacity: 0 },
    ], { duration: 1_100, easing: "cubic-bezier(.2,.7,.3,1)" });
    float.onfinish = () => mark.remove();
  }

  function recognize(pet: HTMLSpanElement, current: Stroke) {
    if (current.reacted) return;
    current.reacted = true;
    skipClick.current = true;
    pet.setPointerCapture(current.pointerId);
  }

  function onPointerDown(event: PointerEvent<HTMLSpanElement>) {
    if (!event.isPrimary || event.button !== 0 || event.currentTarget.dataset.life === "paused") return;
    window.clearTimeout(holdTimer.current);
    const point = { x: event.clientX, y: event.clientY };
    const pet = event.currentTarget;
    const current: Stroke = {
      pointerId: event.pointerId, box: pet.getBoundingClientRect(), start: point, last: point,
      samples: [{ ...point, t: performance.now() }], lastMove: performance.now(), rubTime: 0, fastTime: 0,
      reacted: false, celebrated: false,
    };
    skipClick.current = false;
    stroke.current = current;
    if (performance.now() >= dizzyUntil.current) react("pressed", HOLD_MS + 30);
    holdTimer.current = window.setTimeout(() => {
      if (stroke.current !== current) return;
      recognize(pet, current);
      react("happy", HAPPY_MS);
    }, HOLD_MS);
  }

  /** Rubbing the cursor back and forth over the head without pressing also pets it (three turns, so
   *  just passing over never does). */
  function hoverRub(event: PointerEvent<HTMLSpanElement>) {
    const pet = event.currentTarget;
    if (event.pointerType !== "mouse" || event.buttons !== 0 || pet.dataset.life === "paused") return;
    const point = { x: event.clientX, y: event.clientY };
    const state = hover.current;
    const now = performance.now();
    if (Math.hypot(point.x - state.last.x, point.y - state.last.y) < 1) return;
    const box = pet.getBoundingClientRect();
    const elapsed = now - state.at;
    const dt = Math.max(12, elapsed);
    const velocity = { x: (point.x - state.last.x) / dt, y: (point.y - state.last.y) / dt };
    state.last = point;
    state.at = now;
    state.samples.push({ ...point, t: now });
    const travel = Math.max(3, Math.min(11, box.width * .14));
    const { stroking } = detectStroke(trimSamples(state.samples, now), { minTravel: travel, minTurns: 3 });
    if (!stroking) return;
    react("purr", HAPPY_MS);
    if (!reduced.current) {
      spring.current?.push(velocity, unit((point.x - box.left) * 2 / box.width - 1));
      window.clearTimeout(hoverTimer.current);
      hoverTimer.current = window.setTimeout(() => spring.current?.release(), 140);
      if (now - lastHeart.current >= HEART_GAP_MS) { lastHeart.current = now; floatHeart(point, box); }
    }
  }

  function onPointerMove(event: PointerEvent<HTMLSpanElement>) {
    const current = stroke.current;
    if (!current) hoverRub(event);
    if (!current || current.pointerId !== event.pointerId) return;
    const pet = event.currentTarget;
    const point = { x: event.clientX, y: event.clientY };
    const dx = point.x - current.last.x;
    const dy = point.y - current.last.y;
    if (Math.hypot(dx, dy) < 1) return;
    const now = performance.now();
    const elapsed = now - current.lastMove;
    current.lastMove = now;
    current.last = point;
    const travel = Math.max(3, Math.min(11, current.box.width * .14));
    if (Math.hypot(point.x - current.start.x, point.y - current.start.y) >= travel) {
      window.clearTimeout(holdTimer.current);
    }
    if (elapsed > STROKE_WINDOW_MS) current.rubTime = current.fastTime = 0;
    current.samples.push({ ...point, t: now });
    const { stroking } = detectStroke(trimSamples(current.samples, now), { minTravel: travel });
    const dt = Math.max(12, elapsed);
    const velocity = { x: dx / dt, y: dy / dt };
    if (!reduced.current) {
      spring.current?.push(velocity, unit((point.x - current.box.left) * 2 / current.box.width - 1));
    }
    if (!stroking) return;
    recognize(pet, current);
    if (!reduced.current && now - lastHeart.current >= HEART_GAP_MS) {
      lastHeart.current = now;
      floatHeart(point, current.box);
    }
    const step = Math.min(70, elapsed);
    const speed = Math.hypot(velocity.x, velocity.y) * 176 / Math.max(58, current.box.width);
    current.rubTime += step;
    current.fastTime = speed > 1.35 && elapsed < 130
      ? Math.min(180, current.fastTime + step)
      : Math.max(0, current.fastTime - step);
    if (current.fastTime >= 75 || (pet.dataset.reaction === "giggle" && current.fastTime >= 30)) {
      react("giggle", HAPPY_MS);
      return;
    }
    if (current.rubTime >= 2_200 && !current.celebrated) {
      current.celebrated = true;
      hop.current?.();
    }
    react(current.rubTime >= 650 ? "purr" : "happy", HAPPY_MS);
  }

  function endStroke(event: PointerEvent<HTMLSpanElement>) {
    const current = stroke.current;
    if (!current || current.pointerId !== event.pointerId) return;
    if (event.type === "pointerleave" && event.currentTarget.hasPointerCapture(event.pointerId)) return;
    stroke.current = null;
    window.clearTimeout(holdTimer.current);
    spring.current?.release();
    if (event.type === "pointerup" && !current.reacted) {
      const now = performance.now();
      taps.current = [...taps.current.filter((time) => now - time < 2_500), now];
      if (now < dizzyUntil.current || isTapBurst(taps.current)) {
        taps.current = [];
        dizzyUntil.current = now + DIZZY_MS;
        react("dizzy", DIZZY_MS);
      } else react("bounce", 390);
    }
    else if (event.currentTarget.dataset.reaction === "pressed") delete event.currentTarget.dataset.reaction;
    if (event.type === "pointercancel") skipClick.current = false;
  }

  function onClick(event: MouseEvent<HTMLSpanElement>) {
    if (!skipClick.current || event.detail === 0) return;
    skipClick.current = false;
    event.stopPropagation();
    event.preventDefault();
  }

  return { root, face, body, leftEar, rightEar, hearts, gestures: live && !typing ? {
    onPointerDown, onPointerMove, onPointerUp: endStroke, onPointerCancel: endStroke,
    onPointerLeave: (event: PointerEvent<HTMLSpanElement>) => { hover.current.samples = []; endStroke(event); }, onLostPointerCapture: endStroke, onClick,
  } : {} };
}
