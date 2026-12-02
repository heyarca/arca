type Point = { x: number; y: number };
export type PetActivity = {
  phase: "paused" | "awake" | "dozing" | "waking";
  pointer: Point | null;
};

const DOZE_AFTER = 120_000;
const WAKE_DURATION = 780;
const CURSOR_INTERVAL = 48;
const listeners = new Set<(activity: PetActivity) => void>();
let activity: PetActivity = { phase: "paused", pointer: null };

let stop: (() => void) | undefined;

export function subscribePetActivity(listener: (activity: PetActivity) => void) {
  listeners.add(listener);
  if (listeners.size === 1) stop = trackActivity();
  listener(activity);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) stop?.();
  };
}

function trackActivity() {
  let lastInput = performance.now();
  let lastCursor = -Infinity;
  let dozeTimer = 0;
  let wakeTimer = 0;

  function publish(phase: PetActivity["phase"], pointer: Point | null = activity.pointer) {
    activity = { phase, pointer };
    for (const listener of listeners) listener(activity);
  }

  function scheduleDoze() {
    window.clearTimeout(dozeTimer);
    dozeTimer = window.setTimeout(() => {
      if (activity.phase === "paused") return;
      if (performance.now() - lastInput < DOZE_AFTER) scheduleDoze();
      else publish("dozing", null);
    }, Math.max(1, DOZE_AFTER - (performance.now() - lastInput)));
  }

  function input(event: Event) {
    if (activity.phase === "paused") return;
    lastInput = performance.now();
    const pointer = event instanceof PointerEvent && event.pointerType !== "touch"
      ? { x: event.clientX, y: event.clientY }
      : activity.pointer;
    if (activity.phase === "dozing") {
      publish("waking", pointer);
      wakeTimer = window.setTimeout(() => publish("awake"), WAKE_DURATION);
      scheduleDoze();
    } else if (event instanceof PointerEvent && lastInput - lastCursor >= CURSOR_INTERVAL) {
      lastCursor = lastInput;
      publish(activity.phase, pointer);
    }
  }

  function syncFocus() {
    const focused = !document.hidden && document.hasFocus();
    if (!focused) {
      window.clearTimeout(dozeTimer);
      window.clearTimeout(wakeTimer);
      publish("paused", null);
    } else if (activity.phase === "paused") {
      if (performance.now() - lastInput >= DOZE_AFTER) publish("dozing");
      else {
        publish("awake");
        scheduleDoze();
      }
    }
  }

  function clearPointer() {
    if (activity.pointer) publish(activity.phase, null);
  }

  const inputs = ["pointermove", "pointerdown", "keydown", "wheel"];
  for (const type of inputs) window.addEventListener(type, input, { capture: true, passive: true });
  window.addEventListener("focus", syncFocus);
  window.addEventListener("blur", syncFocus);
  document.addEventListener("visibilitychange", syncFocus);
  document.documentElement.addEventListener("pointerleave", clearPointer);
  syncFocus();

  return () => {
    window.clearTimeout(dozeTimer);
    window.clearTimeout(wakeTimer);
    for (const type of inputs) window.removeEventListener(type, input, true);
    window.removeEventListener("focus", syncFocus);
    window.removeEventListener("blur", syncFocus);
    document.removeEventListener("visibilitychange", syncFocus);
    document.documentElement.removeEventListener("pointerleave", clearPointer);
    activity = { phase: "paused", pointer: null };
  };
}
