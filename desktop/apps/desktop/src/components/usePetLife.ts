import { useEffect, useRef } from "react";
import type { MouseEvent, PointerEvent } from "react";
import { createPetSpring, type PetSpring } from "./petSpring";
import { subscribePetActivity, type PetActivity } from "./petActivity";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

type Reaction = "pressed" | "bounce" | "happy" | "purr" | "giggle";
type Point = { x: number; y: number };
type Stroke = {
  pointerId: number;
  box: DOMRect;
  start: Point;
  last: Point;
  anchor: Point;
  heading: Point | null;
  lastMove: number;
  turnAt: number;
  turns: number;
  rubTime: number;
  fastTime: number;
  reacted: boolean;
  celebrated: boolean;
};

const HOLD_MS = 450;
const TURN_WINDOW_MS = 900;
const HAPPY_MS = 900;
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
      pointerId: event.pointerId, box: pet.getBoundingClientRect(), start: point, last: point, anchor: point,
      heading: null, lastMove: performance.now(), turnAt: 0, turns: 0, rubTime: 0, fastTime: 0,
      reacted: false, celebrated: false,
    };
    skipClick.current = false;
    stroke.current = current;
    react("pressed", HOLD_MS + 30);
    holdTimer.current = window.setTimeout(() => {
      if (stroke.current !== current) return;
      recognize(pet, current);
      react("happy", HAPPY_MS);
    }, HOLD_MS);
  }

  function onPointerMove(event: PointerEvent<HTMLSpanElement>) {
    const current = stroke.current;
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
    if (elapsed > TURN_WINDOW_MS) {
      current.turns = current.rubTime = current.fastTime = 0;
      current.heading = null;
      current.anchor = current.last;
    }
    const sample = { x: point.x - current.anchor.x, y: point.y - current.anchor.y };
    if (Math.hypot(sample.x, sample.y) >= travel) {
      if (current.heading && current.heading.x * sample.x + current.heading.y * sample.y < 0) {
        current.turns = now - current.turnAt <= TURN_WINDOW_MS ? current.turns + 1 : 1;
        current.turnAt = now;
      }
      current.heading = sample;
      current.anchor = point;
    }
    const dt = Math.max(12, elapsed);
    const velocity = { x: dx / dt, y: dy / dt };
    if (!reduced.current) {
      spring.current?.push(velocity, unit((point.x - current.box.left) * 2 / current.box.width - 1));
    }
    if (current.turns < 2 || now - current.turnAt > TURN_WINDOW_MS) return;
    recognize(pet, current);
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
    if (event.type === "pointerup" && !current.reacted) react("bounce", 390);
    else if (event.currentTarget.dataset.reaction === "pressed") delete event.currentTarget.dataset.reaction;
    if (event.type === "pointercancel") skipClick.current = false;
  }

  function onClick(event: MouseEvent<HTMLSpanElement>) {
    if (!skipClick.current || event.detail === 0) return;
    skipClick.current = false;
    event.stopPropagation();
    event.preventDefault();
  }

  return { root, face, body, leftEar, rightEar, gestures: live && !typing ? {
    onPointerDown, onPointerMove, onPointerUp: endStroke, onPointerCancel: endStroke,
    onPointerLeave: endStroke, onLostPointerCapture: endStroke, onClick,
  } : {} };
}
