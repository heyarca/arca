import type { SnapshotStatus } from "../../desktop/src/data/snapshots";

export type Sample =
  | { kind: "skipped" }
  | { kind: "unchanged"; app: string; title: string }
  | { kind: "changed"; app: string; title: string; window: number; hash: string; text: string };

export type PreviousFrame = Pick<Extract<Sample, { kind: "changed" }>, "window" | "title" | "hash">;

export function parseSample(line: string): Sample {
  const value: unknown = JSON.parse(line);
  if (typeof value !== "object" || value === null || !("kind" in value)) throw new Error("Invalid snapshot result");
  if (value.kind === "skipped") return { kind: "skipped" };
  if (!("app" in value) || typeof value.app !== "string" ||
      !("title" in value) || typeof value.title !== "string") throw new Error("Invalid snapshot window");
  const { app, title } = value;
  if (value.kind === "unchanged") return { kind: "unchanged", app, title };
  if (value.kind === "changed" && "window" in value && typeof value.window === "number" &&
      "hash" in value && typeof value.hash === "string" && "text" in value && typeof value.text === "string") {
    return { kind: "changed", app, title, window: value.window, hash: value.hash, text: value.text };
  }
  throw new Error("Invalid snapshot frame");
}

export function isCaptureAllowed(state: {
  mode: SnapshotStatus["mode"]; locked: boolean; suspended: boolean; idleSeconds: number;
}): boolean {
  return state.mode === "on" && !state.locked && !state.suspended && state.idleSeconds <= 120;
}

export function captureLoop(deps: {
  canCapture(): boolean;
  capture(previous: PreviousFrame | null, signal: AbortSignal): Promise<Sample>;
  record(at: Date, sample: Exclude<Sample, { kind: "skipped" }>, text?: string): void;
  failed(): void;
  now(): Date;
}) {
  let previous: PreviousFrame | null = null;
  let pending: AbortController | null = null;
  return {
    reset() {
      previous = null;
      pending?.abort();
    },
    async tick() {
      if (pending || !deps.canCapture()) return;
      const controller = new AbortController();
      pending = controller;
      const sampledAt = deps.now();
      try {
        const sample = await deps.capture(previous, controller.signal);
        if (controller.signal.aborted || !deps.canCapture()) return;
        if (sample.kind === "skipped") {
          previous = null;
          return;
        }
        deps.record(sampledAt, sample, sample.kind === "changed" ? sample.text : undefined);
        if (sample.kind === "changed") previous = { window: sample.window, title: sample.title, hash: sample.hash };
      } catch {
        if (!controller.signal.aborted) deps.failed();
      } finally {
        pending = null;
      }
    },
  };
}
