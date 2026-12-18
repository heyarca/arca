// npm run test:connect — sync decision (docs/ARCA-PEOPLE.md §3) against a fake
// relay and an in-memory store with connect_handles' upsert semantics.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { fetchMyOwners } from "./relay.ts";
import { syncPairings, type ConnectHandleView, type PairingStore } from "./sync.ts";

const ME = "user:0f8fad5b-d9cb-469f-a165-70867728950e";
const OTHER = "user:11111111-2222-4333-8444-555555555555";
const A = "6f1c2b9e-1111-4222-8333-944455556666";
const B = "7a2d3c4f-2222-4333-8444-a55566667777";
const OLD = "8b3e4d5a-3333-4444-8555-b66677778888";

/** Rows keyed by (owner, relayOwnerId), like the table's primary key. */
function memoryStore(seed: { owner: string; handle: string; relayOwnerId: string }[] = []) {
  let clock = Date.UTC(2026, 10, 1);
  const rows = new Map<string, { owner: string; handle: string; relayOwnerId: string; linkedAt: Date }>();
  for (const r of seed) rows.set(`${r.owner}|${r.relayOwnerId}`, { ...r, linkedAt: new Date(clock++) });
  const store: PairingStore = {
    async upsert(owner, owners) {
      for (const o of owners) {
        const k = `${owner}|${o.ownerId}`;
        const prev = rows.get(k);
        rows.set(k, prev ? { ...prev, handle: o.handle } : { owner, handle: o.handle, relayOwnerId: o.ownerId, linkedAt: new Date(clock++) });
      }
    },
    async list(owner) {
      return [...rows.values()]
        .filter((r) => r.owner === owner)
        .sort((a, b) => a.linkedAt.getTime() - b.linkedAt.getTime())
        .map((r): ConnectHandleView => ({ handle: r.handle, relayOwnerId: r.relayOwnerId, linkedAt: r.linkedAt.toISOString() }));
    },
  };
  return { store, rows };
}

function relay(status: number, body: unknown) {
  const impl = (async () => Response.json(body, { status })) as unknown as typeof fetch;
  return () => fetchMyOwners("proof", { baseUrl: "http://relay.test", fetchImpl: impl });
}

const handles = (v: ConnectHandleView[] | null) => v?.map((h) => `${h.handle}:${h.relayOwnerId}`);

describe("syncPairings", () => {
  it("inserts a new owner", async () => {
    const { store } = memoryStore();
    const out = await syncPairings(ME, relay(200, { owners: [{ ownerId: A, handle: "sora", card: null, photoUrl: null }] }), store);
    assert.deepEqual(handles(out), [`sora:${A}`]);
    assert.match(out![0].linkedAt, /^\d{4}-\d{2}-\d{2}T/);
  });

  it("updates the handle of a renamed owner and keeps linkedAt", async () => {
    const { store } = memoryStore([{ owner: ME, handle: "sora", relayOwnerId: A }]);
    const before = await store.list(ME);
    const out = await syncPairings(ME, relay(200, { owners: [{ ownerId: A, handle: "sora2" }] }), store);
    assert.deepEqual(handles(out), [`sora2:${A}`]);
    assert.equal(out![0].linkedAt, before[0].linkedAt);
  });

  it("skips invalid entries and stores the valid ones", async () => {
    const { store } = memoryStore();
    const out = await syncPairings(
      ME,
      relay(200, { owners: [{ ownerId: "nope", handle: "x" }, { ownerId: B, handle: "Bad Handle" }, { ownerId: B, handle: "min" }] }),
      store,
    );
    assert.deepEqual(handles(out), [`min:${B}`]);
  });

  it("never deletes: older pairings and other owners' rows stay", async () => {
    const { store, rows } = memoryStore([
      { owner: ME, handle: "oldcard", relayOwnerId: OLD },
      { owner: OTHER, handle: "theirs", relayOwnerId: A },
    ]);
    const out = await syncPairings(ME, relay(200, { owners: [{ ownerId: A, handle: "sora" }] }), store);
    assert.deepEqual(handles(out), [`oldcard:${OLD}`, `sora:${A}`]);
    assert.equal(rows.get(`${OTHER}|${A}`)?.handle, "theirs");

    const empty = await syncPairings(ME, relay(200, { owners: [] }), store);
    assert.deepEqual(handles(empty), [`oldcard:${OLD}`, `sora:${A}`]);
    assert.equal(rows.size, 3);
  });

  it("is null (502) when the relay fails, and writes nothing", async () => {
    for (const fetchOwners of [
      relay(500, { error: "boom" }),
      relay(401, { error: "bad_proof" }),
      relay(503, { error: "account_login_unavailable" }),
      () => fetchMyOwners("p", { baseUrl: "http://relay.test", fetchImpl: (async () => { throw new TypeError("fetch failed"); }) as unknown as typeof fetch }),
    ]) {
      const { store, rows } = memoryStore([{ owner: ME, handle: "keep", relayOwnerId: OLD }]);
      assert.equal(await syncPairings(ME, fetchOwners, store), null);
      assert.equal(rows.size, 1);
    }
  });

  it("is null when the relay times out", async () => {
    const hang = ((_: unknown, init?: RequestInit) =>
      new Promise((_resolve, reject) => {
        init?.signal?.addEventListener("abort", () => reject(init.signal!.reason));
      })) as unknown as typeof fetch;
    const { store, rows } = memoryStore();
    // AbortSignal.timeout uses an unref'ed timer; keep Node alive while this
    // fake fetch waits, as a real network socket would.
    const keepAlive = setTimeout(() => {}, 1000);
    let out;
    try {
      out = await syncPairings(ME, () => fetchMyOwners("p", { baseUrl: "http://relay.test", fetchImpl: hang, timeoutMs: 50 }), store);
    } finally {
      clearTimeout(keepAlive);
    }
    assert.equal(out, null);
    assert.equal(rows.size, 0);
  });
});
