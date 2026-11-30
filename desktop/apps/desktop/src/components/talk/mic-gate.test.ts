import { expect, it } from "vitest";
import { Gate } from "./mic-gate";
import type { MicFrame } from "./audio";

it.each([44100, 48000])("gates idle PCM and preserves pre-roll at %i Hz", rate => {
  const frames: MicFrame[] = [];
  const gate = new Gate(rate, frame => frames.push(frame));
  const block = new Float32Array(rate * 0.04);
  for (let i = 0; i < 80; i++) gate.push(block);
  expect(frames).toHaveLength(0);
  block.fill(0.25);
  gate.push(block);
  expect(frames).toHaveLength(7);
  expect(frames[5]!.level).toBe(0);
  expect(frames[6]!.pcm).toEqual(new Float32Array(640).fill(0.25));
  block.fill(0);
  for (let i = 0; i < 80; i++) gate.push(block);
  expect(frames).toHaveLength(27);
});
