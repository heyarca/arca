// npm run test:connect — relay client (docs/ARCA-PEOPLE.md §3). Fake fetch and
// a local server on 127.0.0.1 only; never the real relay.

import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { after, before, describe, it } from "node:test";

import { DEFAULT_RELAY_URL, fetchMyOwners, RELAY_TIMEOUT_MS, relayBaseUrl, validOwners } from "./relay.ts";

const A = "6f1c2b9e-1111-4222-8333-944455556666";
const B = "7a2d3c4f-2222-4333-8444-a55566667777";

function fakeFetch(respond: (url: string, init: RequestInit) => Response | Promise<Response>) {
  const calls: { url: string; init: RequestInit }[] = [];
  const impl = (async (input: string | URL | Request, init?: RequestInit) => {
    calls.push({ url: String(input), init: init ?? {} });
    return respond(String(input), init ?? {});
  }) as typeof fetch;
  return { impl, calls };
}

describe("validOwners", () => {
  it("keeps valid entries, normalizes, and drops the rest", () => {
    assert.deepEqual(
      validOwners({
        owners: [
          { ownerId: A.toUpperCase(), handle: " Sora ", card: null, photoUrl: null },
          { ownerId: "not-a-uuid", handle: "ok" },
          { ownerId: B, handle: "-bad" },
          { ownerId: B, handle: "x".repeat(33) },
          { ownerId: B },
          null,
          "junk",
          { ownerId: B, handle: "min_su" },
          { ownerId: B, handle: "duplicate" },
        ],
      }),
      [
        { ownerId: A, handle: "sora" },
        { ownerId: B, handle: "min_su" },
      ],
    );
  });
  it("is null when the body has no owners array", () => {
    for (const body of [null, {}, { owners: "x" }, []]) assert.equal(validOwners(body), null);
  });
  it("accepts an empty list", () => {
    assert.deepEqual(validOwners({ owners: [] }), []);
  });
});

describe("relayBaseUrl", () => {
  it("defaults to the production relay and honours ARCA_CONNECT_RELAY_URL", () => {
    const prev = process.env.ARCA_CONNECT_RELAY_URL;
    try {
      delete process.env.ARCA_CONNECT_RELAY_URL;
      assert.equal(relayBaseUrl(), DEFAULT_RELAY_URL);
      assert.equal(DEFAULT_RELAY_URL, "https://arca-connect.arca-labs.workers.dev");
      process.env.ARCA_CONNECT_RELAY_URL = "http://127.0.0.1:9/";
      assert.equal(relayBaseUrl(), "http://127.0.0.1:9");
    } finally {
      if (prev === undefined) delete process.env.ARCA_CONNECT_RELAY_URL;
      else process.env.ARCA_CONNECT_RELAY_URL = prev;
    }
  });
});

describe("fetchMyOwners (fake fetch)", () => {
  const baseUrl = "http://relay.test";

  it("sends the proof to GET /owners/mine with an 8 s limit", async () => {
    const f = fakeFetch(() => Response.json({ owners: [{ ownerId: A, handle: "sora" }] }));
    assert.deepEqual(await fetchMyOwners("jwt.here", { baseUrl, fetchImpl: f.impl }), [{ ownerId: A, handle: "sora" }]);
    assert.equal(f.calls.length, 1);
    assert.equal(f.calls[0].url, "http://relay.test/owners/mine");
    assert.equal(f.calls[0].init.method, "GET");
    assert.equal((f.calls[0].init.headers as Record<string, string>)["x-arca-proof"], "jwt.here");
    assert.ok(f.calls[0].init.signal instanceof AbortSignal);
    assert.equal(RELAY_TIMEOUT_MS, 8000);
  });

  it("is null on any non-200 answer", async () => {
    for (const status of [201, 401, 404, 500, 503]) {
      const f = fakeFetch(() => Response.json({ owners: [] }, { status }));
      assert.equal(await fetchMyOwners("p", { baseUrl, fetchImpl: f.impl }), null, String(status));
    }
  });

  it("is null on a network error or a malformed body", async () => {
    const down = fakeFetch(() => {
      throw new TypeError("fetch failed");
    });
    assert.equal(await fetchMyOwners("p", { baseUrl, fetchImpl: down.impl }), null);
    const html = fakeFetch(() => new Response("<html>", { status: 200 }));
    assert.equal(await fetchMyOwners("p", { baseUrl, fetchImpl: html.impl }), null);
    const shape = fakeFetch(() => Response.json({ nope: true }));
    assert.equal(await fetchMyOwners("p", { baseUrl, fetchImpl: shape.impl }), null);
  });
});

describe("fetchMyOwners (local server on 127.0.0.1)", () => {
  let server: Server;
  let baseUrl: string;
  let mode: "ok" | "hang" = "ok";
  const seen: { path?: string; proof?: string } = {};

  before(async () => {
    server = createServer((req, res) => {
      seen.path = req.url;
      seen.proof = String(req.headers["x-arca-proof"]);
      if (mode === "hang") return; // never answers
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ owners: [{ ownerId: A, handle: "sora", card: { name: "Sora" }, photoUrl: null }] }));
    });
    await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
    baseUrl = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  });
  after(() => {
    server.closeAllConnections();
    server.close();
  });

  it("reads the owners over real HTTP", async () => {
    mode = "ok";
    assert.deepEqual(await fetchMyOwners("tok", { baseUrl }), [{ ownerId: A, handle: "sora" }]);
    assert.equal(seen.path, "/owners/mine");
    assert.equal(seen.proof, "tok");
  });

  it("gives up after the time limit", async () => {
    mode = "hang";
    const started = Date.now();
    assert.equal(await fetchMyOwners("tok", { baseUrl, timeoutMs: 150 }), null);
    const took = Date.now() - started;
    assert.ok(took >= 140 && took < 3000, `took ${took} ms`);
  });
});
