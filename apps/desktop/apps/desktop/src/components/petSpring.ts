type Direction = { x: number; y: number };

export type PetSpring = {
  push: (velocity: Direction, contactX: number) => void;
  release: () => void;
  reset: () => void;
};

const frames = new Set<(time: number) => void>();
let frame = 0;

function tick(time: number) {
  frame = 0;
  for (const step of frames) step(time);
  if (frames.size) frame = requestAnimationFrame(tick);
}

const clamp = (value: number, limit: number) => Math.max(-limit, Math.min(limit, value));
const axis = () => ({ position: 0, velocity: 0 });

function integrate(spring: ReturnType<typeof axis>, target: number, dt: number, tension: number, damping: number) {
  spring.velocity += (tension * (target - spring.position) - damping * spring.velocity) * dt;
  spring.position += spring.velocity * dt;
  return spring.position;
}

export function createPetSpring(body: HTMLSpanElement, left: HTMLSpanElement | null, right: HTMLSpanElement | null): PetSpring {
  const lean = axis();
  const shift = axis();
  const squash = axis();
  const ears = axis();
  let inputX = 0;
  let inputY = 0;
  let contact = 0;
  let pressed = false;
  let lastInput = 0;
  let previous = 0;

  function reset() {
    frames.delete(step);
    if (!frames.size && frame) {
      cancelAnimationFrame(frame);
      frame = 0;
    }
    previous = lastInput = inputX = inputY = contact = 0;
    pressed = false;
    for (const spring of [lean, shift, squash, ears]) spring.position = spring.velocity = 0;
    body.style.removeProperty("transform");
    left?.style.removeProperty("transform");
    right?.style.removeProperty("transform");
  }

  function step(time: number) {
    const dt = previous ? Math.max(0, Math.min((time - previous) / 1_000, .024)) : 1 / 60;
    previous = time;
    const force = Math.max(0, 1 - (time - lastInput) / 115);
    const vx = inputX * force;
    const vy = inputY * force;
    const tilt = integrate(lean, clamp(contact * 5 + vx * 9, 11), dt, 245, 21);
    const offset = integrate(shift, clamp(vx * 3.8, 5), dt, 270, 23);
    const compress = integrate(squash, clamp(vy * .032 + (pressed ? .035 : 0), .09), dt, 275, 22);
    const follow = integrate(ears, tilt, dt, 155, 12);
    const settled = Math.abs(lean.velocity) < .05 && Math.abs(shift.velocity) < .05 &&
      Math.abs(squash.velocity) < .01 && Math.abs(ears.velocity) < .05 &&
      Math.abs(lean.position - contact * 5) < .025 && Math.abs(shift.position) < .025 &&
      Math.abs(squash.position - (pressed ? .035 : 0)) < .001 && Math.abs(follow - tilt) < .025;
    if (!pressed && settled) {
      reset();
      return;
    }
    body.style.transform = `translateX(${offset}%) rotate(${tilt}deg) scale(${1 + compress * .65}, ${1 - compress})`;
    const lag = clamp((follow - tilt) * 1.55, 13);
    if (left) left.style.transform = `rotate(${lag}deg)`;
    if (right) right.style.transform = `rotate(${lag * .78}deg)`;

    // A held, stationary pointer needs no frames once the pose has settled.
    if (pressed && force === 0 && settled) {
      frames.delete(step);
      previous = 0;
    }
  }

  function start() {
    frames.add(step);
    if (!frame) frame = requestAnimationFrame(tick);
  }

  return {
    push(velocity, contactX) {
      inputX = velocity.x;
      inputY = velocity.y;
      contact = contactX;
      lastInput = performance.now();
      pressed = true;
      start();
    },
    release() {
      if (!pressed) return;
      inputX = inputY = contact = 0;
      pressed = false;
      start();
    },
    reset,
  };
}
