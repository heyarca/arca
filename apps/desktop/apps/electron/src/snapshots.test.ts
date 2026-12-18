import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { afterEach, describe, expect, it, vi } from "vitest";
import { captureLoop, isCaptureAllowed, parseSample, type Sample } from "./snapshotCapture";
import { snapshotStore } from "./snapshotStore";

const at = (day: number) => new Date(2026, 0, day, 12);
const app = { app: "TextEdit", title: "Arca Desktop Roadmap" };
const changed: Sample = { kind: "changed", ...app, window: 1, hash: "8", text: "Local text" };
const unchanged: Sample = { kind: "unchanged", ...app };

function fixture() {
  const directory = mkdtempSync(join(tmpdir(), "arca-snapshot-test-"));
  const path = join(directory, "local.sqlite");
  const store = snapshotStore(path);
  cleanups.push(() => { store.close(); rmSync(directory, { recursive: true, force: true }); });
  return { path, store };
}

const cleanups: (() => void)[] = [];
afterEach(() => { for (const cleanup of cleanups.splice(0)) cleanup(); });

describe("screen snapshots", () => {
  it("does not spawn OCR while off, idle, locked, or asleep", async () => {
    const capture = vi.fn(async () => changed);
    const active = { mode: "on", locked: false, suspended: false, idleSeconds: 0 } satisfies Parameters<typeof isCaptureAllowed>[0];
    let state: Parameters<typeof isCaptureAllowed>[0] = active;
    const canCapture = () => isCaptureAllowed(state);
    const record = vi.fn();
    const loop = captureLoop({ canCapture, capture, record, failed: vi.fn(), now: () => at(1) });
    for (const blocked of [{ ...active, mode: "off" }, { ...active, mode: "paused" },
      { ...active, idleSeconds: 121 }, { ...active, locked: true }, { ...active, suspended: true }] satisfies typeof state[]) {
      state = blocked;
      await loop.tick();
    }
    expect(capture).not.toHaveBeenCalled();
    expect(record).not.toHaveBeenCalled();
    state = { ...active, idleSeconds: 120 };
    await loop.tick();
    expect(capture).toHaveBeenCalledOnce();
  });

  it("rolls unchanged frames into activity without a second text row", async () => {
    const { path, store } = fixture();
    const capture = vi.fn().mockResolvedValueOnce(changed).mockResolvedValueOnce(unchanged);
    const loop = captureLoop({
      canCapture: () => true, capture,
      record: (time, sample, text) => store.record(time, sample, text),
      failed: vi.fn(), now: () => at(1),
    });
    await loop.tick();
    await loop.tick();
    expect(capture.mock.calls[1]?.[0]).toEqual({ window: 1, hash: "8", title: app.title });
    expect(store.days(at(1), ["Arca", "Arca Desktop"])).toEqual([{
      day: "2026-01-01",
      apps: [{ name: "TextEdit", seconds: 60 }],
      projects: [{ name: "Arca Desktop", seconds: 60 }],
    }]);
    const db = new DatabaseSync(path, { readOnly: true });
    try {
      expect(db.prepare("SELECT app, title, text FROM snapshots").all()).toEqual([{ ...app, text: "Local text" }]);
      expect(statSync(path).mode & 0o777).toBe(0o600);
    } finally { db.close(); }
  });

  it("never persists an in-flight capture after pause or delete", async () => {
    let resolve: (sample: Sample) => void = () => {};
    const capture = () => new Promise<Sample>(done => { resolve = done; });
    const record = vi.fn();
    const loop = captureLoop({ canCapture: () => true, capture, record, failed: vi.fn(), now: () => at(1) });
    const pending = loop.tick();
    loop.reset();
    resolve(changed);
    await pending;
    expect(record).not.toHaveBeenCalled();
  });

  it("keeps 30 local calendar days and prunes both tables", () => {
    const { path, store } = fixture();
    store.record(at(1), app, "old");
    store.record(at(2), app, "keep");
    expect(store.days(at(31), []).map(day => day.day)).toEqual(["2026-01-02"]);
    const db = new DatabaseSync(path, { readOnly: true });
    try { expect(db.prepare("SELECT text FROM snapshots").all()).toEqual([{ text: "keep" }]); }
    finally { db.close(); }
  });

  it("deletes all rows and removes the database file without recreating it on read", () => {
    const { store } = fixture();
    store.record(at(1), app, "text");
    expect(store.bytes()).toBeGreaterThan(0);
    store.deleteAll();
    expect(store.days(at(1), [])).toEqual([]);
    expect(store.bytes()).toBe(0);
    store.record(at(2), app, "new");
    expect(store.days(at(2), []).map(day => day.day)).toEqual(["2026-01-02"]);
  });

  it("rejects invalid helper output and strips fields outside the local text contract", () => {
    expect(() => parseSample('{"kind":"changed","image":"png"}')).toThrow();
    expect(parseSample(JSON.stringify({ ...changed, image: "png" }))).toEqual(changed);
  });
});
