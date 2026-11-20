// npm run test:connect — the two route handlers (docs/ARCA-PEOPLE.md §3.1).
// Without a database only the decisions that need no account lookup run.
// Everything that reads `users` runs only when PEOPLE_TEST_DATABASE_URL points
// at a disposable Postgres (same rule as lib/people/store.test.ts); the sync
// route talks to a fake relay on 127.0.0.1.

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
process.env.ARCA_BETA_SIGNING_SECRET = "connect-routes-test-beta-secret";

const USER_ID = "0f8fad5b-d9cb-469f-a165-70867728950e";
const ORG_ID = "00000000-0000-4000-8000-0000000000aa";
const A = "6f1c2b9e-1111-4222-8333-944455556666";
const B = "7a2d3c4f-2222-4333-8444-a55566667777";
const OLD = "8b3e4d5a-3333-4444-8555-b66677778888";

async function privateJwk(): Promise<string> {
  const { privateKey } = await generateKeyPair("ES256", { extractable: true });
  return JSON.stringify({ ...(await exportJWK(privateKey)), kid: "routes-test" });
}

/** A private JWK whose `d` belongs to another key pair. */
async function mismatchedJwk(): Promise<string> {
  const a = JSON.parse(await privateJwk());
  const b = JSON.parse(await privateJwk());
  return JSON.stringify({ ...a, d: b.d });
}

const session = await import("../arca/session.ts");
const device = await import("../arca/device.ts");
const beta = await import("../beta.ts");
const proofRoute = await import("../../app/api/brain/connect/proof/route.ts");
const syncRoute = await import("../../app/api/brain/connect/sync/route.ts");

const sessionOf = (userId: string) => session.issueSession({ userId, organizationId: ORG_ID, email: "x@y.z" });
const post = (headers: Record<string, string> = {}) => new Request("http://arca.test/x", { method: "POST", headers });
const asUser = async () => post({ authorization: `Bearer ${await sessionOf(USER_ID)}` });
const asDevice = (token = device.issueDeviceToken().token) => post({ "x-arca-device": token });
const asInvite = () => {
  const g = beta.signGrant("tester@thezonebio.com");
  return post({ "x-arca-token": `${g.email}.${g.exp}.${g.sig}` });
};
const anonymous = () => post();

async function json(res: Response) {
  return { status: res.status, body: await res.json() };
}

describe("without a database", { skip: DB_URL ? "database configured" : false }, () => {
  beforeEach(async () => {
    process.env.ARCA_CONNECT_PROOF_KEY = await privateJwk();
  });

  for (const [name, route] of [["proof", proofRoute], ["sync", syncRoute]] as const) {
    it(`${name}: 401 without credentials`, async () => {
      assert.deepEqual(await json(await route.POST(anonymous())), { status: 401, body: { error: "unauthorized" } });
    });
    it(`${name}: 503 for a device whose claim cannot be checked and 403 for an invite owner`, async () => {
      assert.deepEqual(await json(await route.POST(asDevice())), { status: 503, body: { error: "unavailable" } });
      assert.deepEqual(await json(await route.POST(asInvite())), { status: 403, body: { error: "sign_in_required" } });
    });
    it(`${name}: 503 unavailable when the account cannot be checked`, async () => {
      assert.deepEqual(await json(await route.POST(await asUser())), { status: 503, body: { error: "unavailable" } });
    });
  }
});

describe("with Postgres", { skip: DB_URL ? false : "PEOPLE_TEST_DATABASE_URL not set" }, () => {
  let relay: Server;
  let reply: { status: number; body: unknown } | "hang" = { status: 200, body: { owners: [] } };
  const proofs: string[] = [];
  let db: typeof import("../db/client.ts");
  let schema: typeof import("../db/schema.ts");
  let orm: typeof import("drizzle-orm");
  let identity: typeof import("../arca/identity.ts");

  const rows = async () =>
    (await db.db()!.select().from(schema.connectHandles)).map(
      (r) => `${r.owner}|${r.handle}|${r.relayOwnerId}`,
    );

  /** A device token whose device row points at `userId`. */
  async function linkedDevice(userId: string): Promise<string> {
    const { deviceId, token } = device.issueDeviceToken();
    await db.db()!.insert(schema.devices).values({ id: deviceId, userId, organizationId: ORG_ID, claimedAt: new Date() });
    return token;
  }

  before(async () => {
    relay = createServer((req, res) => {
      proofs.push(String(req.headers["x-arca-proof"]));
      if (reply === "hang" || req.url !== "/owners/mine") return;
      res.writeHead(reply.status, { "content-type": "application/json" });
      res.end(JSON.stringify(reply.body));
    });
    await new Promise<void>((r) => relay.listen(0, "127.0.0.1", r));
    process.env.ARCA_CONNECT_RELAY_URL = `http://127.0.0.1:${(relay.address() as AddressInfo).port}`;
    db = await import("../db/client.ts");
    schema = await import("../db/schema.ts");
    orm = await import("drizzle-orm");
    identity = await import("../arca/identity.ts");
    await (await import("../people/schema-bootstrap.ts")).ensurePeopleSchema();
  });
  beforeEach(async () => {
    process.env.ARCA_CONNECT_PROOF_KEY = await privateJwk();
    await db.db()!.execute(orm.sql.raw("truncate connect_handles, devices, users, organizations restart identity cascade"));
    await db.db()!.insert(schema.organizations).values({ id: ORG_ID, name: "t" });
    await db.db()!.insert(schema.users).values({ id: USER_ID, email: "me@thezonebio.com", organizationId: ORG_ID });
    proofs.length = 0;
    reply = { status: 200, body: { owners: [] } };
  });
  after(async () => {
    relay.closeAllConnections();
    relay.close();
    await (db.db() as unknown as { $client: { end: () => Promise<void> } }).$client.end();
  });

  describe("POST /api/brain/connect/proof", () => {
    it("200 for a signed-in session of a real account, not cached", async () => {
      const before = Math.floor(Date.now() / 1000);
      const res = await proofRoute.POST(await asUser());
      assert.equal(res.headers.get("cache-control"), "no-store");
      const { status, body } = await json(res);
      assert.equal(status, 200);
      assert.deepEqual(Object.keys(body).sort(), ["expiresAt", "proof"]);
      const claims = decodeJwt(body.proof);
      assert.equal(claims.sub, `user:${USER_ID}`);
      assert.ok(claims.iat! >= before);
      assert.equal(new Date(body.expiresAt).getTime(), claims.exp! * 1000);
      assert.ok(!JSON.stringify(body).includes(JSON.parse(process.env.ARCA_CONNECT_PROOF_KEY!).d));
    });

    it("200 for a device linked to a real account", async () => {
      const { status, body } = await json(await proofRoute.POST(asDevice(await linkedDevice(USER_ID))));
      assert.equal(status, 200);
      assert.equal(decodeJwt(body.proof).sub, `user:${USER_ID}`);
    });

    it("403 for a device claimed to its synthetic @arca.device user", async () => {
      const { deviceId, token } = device.issueDeviceToken();
      // What GET /api/arca/profile does for a device-only install.
      const synthetic = await identity.ensureDeviceUser(deviceId);
      assert.ok(synthetic);
      assert.deepEqual(await json(await proofRoute.POST(asDevice(token))), { status: 403, body: { error: "sign_in_required" } });
      assert.deepEqual(await json(await proofRoute.POST(post({ authorization: `Bearer ${await sessionOf(synthetic.userId)}` }))), {
        status: 403,
        body: { error: "sign_in_required" },
      });
    });

    it("403 for an unlinked device and an invite owner; 401 without credentials", async () => {
      assert.deepEqual(await json(await proofRoute.POST(asDevice())), { status: 403, body: { error: "sign_in_required" } });
      assert.deepEqual(await json(await proofRoute.POST(asInvite())), { status: 403, body: { error: "sign_in_required" } });
      assert.deepEqual(await json(await proofRoute.POST(anonymous())), { status: 401, body: { error: "unauthorized" } });
    });

    it("403 for a session whose account no longer exists", async () => {
      const gone = await sessionOf("99999999-8888-4777-8666-555555555555");
      assert.deepEqual(await json(await proofRoute.POST(post({ authorization: `Bearer ${gone}` }))), {
        status: 403,
        body: { error: "sign_in_required" },
      });
    });

    it("503 when the key is missing, invalid or mismatched", async () => {
      for (const raw of [undefined, "{\"kty\":\"EC\"}", await mismatchedJwk()]) {
        if (raw === undefined) delete process.env.ARCA_CONNECT_PROOF_KEY;
        else process.env.ARCA_CONNECT_PROOF_KEY = raw;
        assert.deepEqual(await json(await proofRoute.POST(await asUser())), { status: 503, body: { error: "connect_proof_unconfigured" } });
      }
    });
  });

  describe("POST /api/brain/connect/sync", () => {
    it("401 / 403 before calling the relay", async () => {
      assert.equal((await syncRoute.POST(anonymous())).status, 401);
      assert.deepEqual(await json(await syncRoute.POST(asDevice())), { status: 403, body: { error: "sign_in_required" } });
      const { deviceId, token } = device.issueDeviceToken();
      await identity.ensureDeviceUser(deviceId);
      assert.deepEqual(await json(await syncRoute.POST(asDevice(token))), { status: 403, body: { error: "sign_in_required" } });
      assert.equal(proofs.length, 0);
    });

    it("syncs for a device linked to a real account", async () => {
      reply = { status: 200, body: { owners: [{ ownerId: A, handle: "sora" }] } };
      const r = await json(await syncRoute.POST(asDevice(await linkedDevice(USER_ID))));
      assert.equal(r.status, 200);
      assert.deepEqual(r.body.handles.map((h: { handle: string }) => h.handle), ["sora"]);
      assert.equal(decodeJwt(proofs[0]).sub, `user:${USER_ID}`);
    });

    it("503 without a key, before calling the relay", async () => {
      const key = process.env.ARCA_CONNECT_PROOF_KEY;
      delete process.env.ARCA_CONNECT_PROOF_KEY;
      try {
        assert.deepEqual(await json(await syncRoute.POST(await asUser())), { status: 503, body: { error: "connect_proof_unconfigured" } });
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
      let r = await json(await syncRoute.POST(await asUser()));
      assert.equal(r.status, 200);
      assert.deepEqual(r.body.handles.map((h: { handle: string }) => h.handle).sort(), ["oldcard", "sora"]);
      assert.equal(decodeJwt(proofs[0]).sub, me);

      reply = { status: 200, body: { owners: [{ ownerId: A, handle: "sora2" }, { ownerId: B, handle: "min" }] } };
      r = await json(await syncRoute.POST(await asUser()));
      assert.deepEqual(r.body.handles.map((h: { handle: string; relayOwnerId: string }) => `${h.handle}:${h.relayOwnerId}`).sort(), [
        `min:${B}`,
        `oldcard:${OLD}`,
        `sora2:${A}`,
      ]);
      for (const h of r.body.handles) assert.ok(!Number.isNaN(Date.parse(h.linkedAt)));

      reply = { status: 200, body: { owners: [] } };
      r = await json(await syncRoute.POST(await asUser()));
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
      assert.deepEqual(await json(await syncRoute.POST(await asUser())), { status: 502, body: { error: "relay_unreachable" } });
      assert.deepEqual(await rows(), []);
    });

    it("502 relay_unreachable when the relay does not answer in 8 s", { timeout: 15_000 }, async () => {
      reply = "hang";
      const started = Date.now();
      assert.deepEqual(await json(await syncRoute.POST(await asUser())), { status: 502, body: { error: "relay_unreachable" } });
      const took = Date.now() - started;
      assert.ok(took >= 7900 && took < 12_000, `took ${took} ms`);
    });
  });
});
