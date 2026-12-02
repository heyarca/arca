import { useEffect, useRef, useState } from "react";
import type { MouseEvent, PointerEvent } from "react";
import { subscribePetActivity, type PetActivity } from "./petActivity";

type Reaction = "pressed" | "bounce" | "happy";
type Stroke = {
  pointerId: number;
  startX: number;
  startY: number;
  last: number;
  anchor: number;
  direction: number;
  turns: number[];
  reacted: boolean;
};

const HOLD_MS = 450;
const TURN_WINDOW_MS = 900;
const HAPPY_MS = 1_000;
const HAPPY_COOLDOWN_MS = 1_350;
const randomDelay = (min: number, max: number) => min + Math.random() * (max - min);

export function usePetLife({ live, idle, typing }: { live: boolean; idle: boolean; typing: boolean }) {
  const root = useRef<HTMLSpanElement>(null);
  const face = useRef<HTMLSpanElement>(null);
  const [reaction, setReaction] = useState<Reaction>();
  const stroke = useRef<Stroke | null>(null);
  const holdTimer = useRef(0);
  const reactionTimer = useRef(0);
  const nextHappy = useRef(0);
  const skipClick = useRef(false);

  useEffect(() => {
    const element = root.current;
    if (!live || !element || typeof IntersectionObserver === "undefined") return;
    const pet = element;
    let blinkTimer = 0;
    let hopTimer = 0;
    let breathTimer = 0;
    let active = false;
    let visible = false;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const reduced = () => reduce?.matches ?? false;

    function scheduleBlink() {
      blinkTimer = window.setTimeout(() => {
        const blink = Math.random() < .18 ? "double" : "single";
        pet.dataset.blink = blink;
        blinkTimer = window.setTimeout(() => {
          delete pet.dataset.blink;
          scheduleBlink();
        }, blink === "double" ? 390 : 145);
      }, randomDelay(2_000, 6_000));
    }

    function scheduleHop() {
      if (!idle || reduced()) return;
      hopTimer = window.setTimeout(() => {
        if (!pet.dataset.reaction) {
          pet.dataset.hop = "true";
          hopTimer = window.setTimeout(() => {
            delete pet.dataset.hop;
            scheduleHop();
          }, 680);
        } else scheduleHop();
      }, randomDelay(20_000, 60_000));
    }

    function scheduleBreath() {
      if (!idle || reduced()) return;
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
      pet.dataset.life = state;
      const awake = state === "awake";
      if (awake !== active) {
        active = awake;
        if (awake && !typing) {
          scheduleBlink();
          scheduleHop();
          scheduleBreath();
        } else stopIdle();
      }
      if (state === "paused") {
        window.clearTimeout(holdTimer.current);
        window.clearTimeout(reactionTimer.current);
        stroke.current = null;
        skipClick.current = false;
        setReaction(undefined);
      }
      const eyes = face.current;
      if (!eyes) return;
      if (state === "paused" || state === "dozing" || !pointer || reduced()) {
        eyes.style.removeProperty("--pet-look-x");
        eyes.style.removeProperty("--pet-look-y");
        return;
      }
      const box = pet.getBoundingClientRect();
      const x = Math.max(-1, Math.min(1, (pointer.x - box.left - box.width / 2) / (box.width * 1.5)));
      const y = Math.max(-1, Math.min(1, (pointer.y - box.top - box.height / 2) / (box.height * 1.5)));
      eyes.style.setProperty("--pet-look-x", `${(x * 4).toFixed(1)}%`);
      eyes.style.setProperty("--pet-look-y", `${(y * 2.8).toFixed(1)}%`);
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
    };
  }, [live, idle, typing]);

  useEffect(() => () => window.clearTimeout(reactionTimer.current), []);

  function react(next: Reaction, duration: number) {
    window.clearTimeout(reactionTimer.current);
    setReaction(next);
    reactionTimer.current = window.setTimeout(() => setReaction(undefined), duration);
  }

  function delight(current: Stroke) {
    current.reacted = true;
    skipClick.current = true;
    if (performance.now() < nextHappy.current) return;
    nextHappy.current = performance.now() + HAPPY_COOLDOWN_MS;
    react("happy", HAPPY_MS);
  }

  function onPointerDown(event: PointerEvent<HTMLSpanElement>) {
    if (!event.isPrimary || event.button !== 0) return;
    window.clearTimeout(holdTimer.current);
    const current: Stroke = { pointerId: event.pointerId, startX: event.clientX, startY: event.clientY,
      last: event.clientX, anchor: event.clientX, direction: 0, turns: [], reacted: false };
    skipClick.current = false;
    stroke.current = current;
    if (reaction !== "happy") react("pressed", HOLD_MS + 30);
    holdTimer.current = window.setTimeout(() => {
      if (stroke.current !== current) return;
      const pet = root.current;
      pet?.setPointerCapture(current.pointerId);
      delight(current);
    }, HOLD_MS);
  }

  function onPointerMove(event: PointerEvent<HTMLSpanElement>) {
    const current = stroke.current;
    if (!current || current.pointerId !== event.pointerId || current.reacted) return;
    const travel = Math.max(3, Math.min(11, event.currentTarget.offsetWidth * .14));
    if (Math.hypot(event.clientX - current.startX, event.clientY - current.startY) >= travel) {
      window.clearTimeout(holdTimer.current);
    }
    const delta = event.clientX - current.last;
    if (Math.abs(delta) <= .5) return;
    const direction = Math.sign(delta);
    const now = performance.now();
    if (current.direction && direction !== current.direction && Math.abs(current.last - current.anchor) >= travel) {
      current.turns = current.turns.filter((turn) => now - turn <= TURN_WINDOW_MS);
      current.turns.push(now);
      current.anchor = current.last;
      current.direction = direction;
      if (current.turns.length >= 3) {
        event.currentTarget.setPointerCapture(event.pointerId);
        delight(current);
      }
    } else if (!current.direction) current.direction = direction;
    current.last = event.clientX;
  }

  function endStroke(event: PointerEvent<HTMLSpanElement>) {
    const current = stroke.current;
    if (!current || current.pointerId !== event.pointerId) return;
    stroke.current = null;
    window.clearTimeout(holdTimer.current);
    if (event.type === "pointerup" && !current.reacted && reaction !== "happy") {
      react("bounce", 390);
    } else if (reaction === "pressed") setReaction(undefined);
    if (event.type === "pointercancel") skipClick.current = false;
  }

  function onClick(event: MouseEvent<HTMLSpanElement>) {
    if (!skipClick.current || event.detail === 0) return;
    skipClick.current = false;
    event.stopPropagation();
    event.preventDefault();
  }

  return { root, face, reaction, gestures: live && !typing ? {
    onPointerDown, onPointerMove, onPointerUp: endStroke, onPointerCancel: endStroke,
    onPointerLeave: endStroke, onLostPointerCapture: endStroke, onClick,
  } : {} };
}
