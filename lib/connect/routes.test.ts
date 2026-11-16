// npm run test:connect — the two route handlers (docs/ARCA-PEOPLE.md §3).
// Proof decisions need no database. The sync route runs end to end only when
// PEOPLE_TEST_DATABASE_URL points at a disposable Postgres (same rule as
// lib/people/store.test.ts), against a fake relay on 127.0.0.1.

import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { after, before, beforeEach, describe, it } from "node:test";

import { decodeJwt, exportJWK, generateKeyPair } from "jose";

const DB_URL = process.env.PEOPLE_TEST_DATABASE_URL?.trim();
if (DB_URL) process.env.DATABASE_URL = DB_URL;
else delete process.env.DATABASE_URL;
process.env.ARCA_SESSION_SECRET = "connect-routes-test-session-secret";
process.env.ARCA_DEVICE_SECRET = "connect-routes-test-device-secret";

const USER_ID = "0f8fad5b-d9cb-469f-a165-70867728950e";
const ORG_ID = "00000000-0000-4000-8000-0000000000aa";
const A = "6f1c2b9e-1111-4222-8333-944455556666";
const B = "7a2d3c4f-2222-4333-8444-a55566667777";
const OLD = "8b3e4d5a-3333-4444-8555-b66677778888";

async function privateJwk(): Promise<string> {
  const { privateKey } = await generateKeyPair("ES256", { extractable: true });
  return JSON.stringify({ ...(await exportJWK(privateKey)), kid: "routes-test" });
}

const session = await import("../arca/session.ts");
const device = await import("../arca/device.ts");
const proofRoute = await import("../../app/api/brain/connect/proof/route.ts");
const syncRoute = await import("../../app/api/brain/connect/sync/route.ts");

const userToken = await session.issueSession({ userId: USER_ID, organizationId: ORG_ID, email: "me@thezonebio.com" });
const asUser = () => new Request("http://arca.test/x", { method: "POST", headers: { authorization: `Bearer ${userToken}` } });
const asDevice = () => new Request("http://arca.test/x", { method: "POST", headers: { "x-arca-device": device.issueDeviceToken().token } });
const anonymous = () => new Request("http://arca.test/x", { method: "POST" });

async function json(res: Response) {
  return { status: res.status, body: await res.json() };
}

describe("POST /api/brain/connect/proof", () => {
  beforeEach(async () => {
    process.env.ARCA_CONNECT_PROOF_KEY = await privateJwk();
  });

  it("401 without credentials", async () => {
    assert.deepEqual(await json(await proofRoute.POST(anonymous())), { status: 401, body: { error: "unauthorized" } });
  });

  it("403 sign_in_required for an unlinked device", async () => {
    assert.deepEqual(await json(await proofRoute.POST(asDevice())), { status: 403, body: { error: "sign_in_required" } });
  });

  it("503 when the key is missing or invalid, without echoing it", async () => {
    for (const raw of [undefined, "{\"kty\":\"EC\"}"]) {
      if (raw === undefined) delete process.env.ARCA_CONNECT_PROOF_KEY;
      else process.env.ARCA_CONNECT_PROOF_KEY = raw;
      assert.deepEqual(await json(await proofRoute.POST(asUser())), { status: 503, body: { error: "connect_proof_unconfigured" } });
    }
  });

  it("200 with a proof for the signed-in account", async () => {
    const before = Math.floor(Date.now() / 1000);
    const { status, body } = await json(await proofRoute.POST(asUser()));
    assert.equal(status, 200);
    assert.deepEqual(Object.keys(body).sort(), ["expiresAt", "proof"]);
    const claims = decodeJwt(body.proof);
    assert.equal(claims.sub, `user:${USER_ID}`);
    assert.ok(claims.iat! >= before);
    assert.equal(new Date(body.expiresAt).getTime(), claims.exp! * 1000);
    assert.ok(!JSON.stringify(body).includes(JSON.parse(process.env.ARCA_CONNECT_PROOF_KEY!).d));
  });
});

describe("POST /api/brain/connect/sync without a database", { skip: DB_URL ? "database configured" : false }, () => {
  it("answers 503 like every brain route", async () => {
    const res = await syncRoute.POST(asUser());
    assert.equal(res.status, 503);
  });
});

describe("POST /api/brain/connect/sync (Postgres + local fake relay)", { skip: DB_URL ? false : "PEOPLE_TEST_DATABASE_URL not set" }, () => {
  let relay: Server;
  let reply: { status: number; body: unknown } | "hang" = { status: 200, body: { owners: [] } };
  const proofs: string[] = [];
  let db: typeof import("../db/client.ts");
  let schema: typeof import("../db/schema.ts");
  let orm: typeof import("drizzle-orm");

  const rows = async () =>
    (await db.db()!.select().from(schema.connectHandles)).map(
      (r) => `${r.owner}|${r.handle}|${r.relayOwnerId}`,
    );

  before(async () => {
    relay = createServer((req, res) => {
      proofs.push(String(req.headers["x-arca-proof"]));
      if (reply === "hang" || req.url !== "/owners/mine") return;
      res.writeHead(reply.status, { "content-type": "application/json" });
      res.end(JSON.stringify(reply.body));
    });
    await new Promise<void>((r) => relay.listen(0, "127.0.0.1", r));
    process.env.ARCA_CONNECT_RELAY_URL = `http://127.0.0.1:${(relay.address() as AddressInfo).port}`;
    process.env.ARCA_CONNECT_PROOF_KEY = await privateJwk();
    db = await import("../db/client.ts");
    schema = await import("../db/schema.ts");
    orm = await import("drizzle-orm");
    await (await import("../people/schema-bootstrap.ts")).ensurePeopleSchema();
  });
  beforeEach(async () => {
    await db.db()!.execute(orm.sql.raw("truncate connect_handles, devices, users, organizations restart identity cascade"));
    await db.db()!.insert(schema.organizations).values({ id: ORG_ID, name: "t" });
    await db.db()!.insert(schema.users).values({ id: USER_ID, email: "me@thezonebio.com", organizationId: ORG_ID });
    proofs.length = 0;
  });
  after(async () => {
    relay.closeAllConnections();
    relay.close();
    await (db.db() as unknown as { $client: { end: () => Promise<void> } }).$client.end();
  });

  it("401 / 403 before calling the relay", async () => {
    assert.equal((await syncRoute.POST(anonymous())).status, 401);
    assert.deepEqual(await json(await syncRoute.POST(asDevice())), { status: 403, body: { error: "sign_in_required" } });
    assert.equal(proofs.length, 0);
  });

  it("503 without a key, before calling the relay", async () => {
    const key = process.env.ARCA_CONNECT_PROOF_KEY;
    delete process.env.ARCA_CONNECT_PROOF_KEY;
    try {
      assert.deepEqual(await json(await syncRoute.POST(asUser())), { status: 503, body: { error: "connect_proof_unconfigured" } });
    } finally {
      process.env.ARCA_CONNECT_PROOF_KEY = key;
    }
    assert.equal(proofs.length, 0);
  });

  it("inserts, renames, skips invalid entries, never deletes", async () => {
    const me = `user:${USER_ID}`;
    await db.db()!.insert(schema.connectHandles).values([
      { owner: me, handle: "oldcard", relayOwnerId: OLD },
      { owner: "user:11111111-2222-4333-8444-555555555555", handle: "theirs", relayOwnerId: A },
    ]);

    reply = { status: 200, body: { owners: [{ ownerId: A, handle: "sora", card: null, photoUrl: null }, { ownerId: "x", handle: "bad" }] } };
    let r = await json(await syncRoute.POST(asUser()));
    assert.equal(r.status, 200);
    assert.deepEqual(r.body.handles.map((h: { handle: string }) => h.handle).sort(), ["oldcard", "sora"]);
    assert.equal(decodeJwt(proofs[0]).sub, me);

    reply = { status: 200, body: { owners: [{ ownerId: A, handle: "sora2" }, { ownerId: B, handle: "min" }] } };
    r = await json(await syncRoute.POST(asUser()));
    assert.deepEqual(r.body.handles.map((h: { handle: string; relayOwnerId: string }) => `${h.handle}:${h.relayOwnerId}`).sort(), [
      `min:${B}`,
      `oldcard:${OLD}`,
      `sora2:${A}`,
    ]);
    for (const h of r.body.handles) assert.ok(!Number.isNaN(Date.parse(h.linkedAt)));

    reply = { status: 200, body: { owners: [] } };
    r = await json(await syncRoute.POST(asUser()));
    assert.equal(r.body.handles.length, 3);
    assert.deepEqual((await rows()).sort(), [
      `user:11111111-2222-4333-8444-555555555555|theirs|${A}`,
      `${me}|min|${B}`,
      `${me}|sora2|${A}`,
      `${me}|oldcard|${OLD}`,
    ].sort());
  });

  it("502 relay_unreachable on a relay error, writing nothing", async () => {
    reply = { status: 500, body: { error: "boom" } };
    assert.deepEqual(await json(await syncRoute.POST(asUser())), { status: 502, body: { error: "relay_unreachable" } });
    assert.deepEqual(await rows(), []);
  });

  it("502 relay_unreachable when the relay does not answer in 8 s", { timeout: 15_000 }, async () => {
    reply = "hang";
    const started = Date.now();
    assert.deepEqual(await json(await syncRoute.POST(asUser())), { status: 502, body: { error: "relay_unreachable" } });
    const took = Date.now() - started;
    assert.ok(took >= 7900 && took < 12_000, `took ${took} ms`);
  });
});
