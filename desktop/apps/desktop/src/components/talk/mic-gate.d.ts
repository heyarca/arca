import type { MicFrame } from "./audio";

export class Gate {
  constructor(rate: number, receive: (frame: MicFrame) => void);
  push(samples: Float32Array): void;
}
