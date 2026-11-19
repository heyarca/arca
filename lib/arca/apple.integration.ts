import { test } from "node:test";
import assert from "node:assert/strict";
import { startTestPostgres } from "../db/test-postgres.ts";
import { createAppleSignInStore, identityFromClaims, isAppleNonce } from "./apple.ts";
import { writeDeviceClaim } from "./identity.ts";

// The Apple signature-verification boundary supplies synthetic, already-verified claims.
const identity = (nonce: string, email = "synthetic@example.test") =>
  identityFromClaims({ nonce, email, email_verified: true, sub: "synthetic-subject" }, nonce);

async function fixtures() {
  const pg = await startTestPostgres();
  try {
    await pg.client.unsafe(`CREATE TABLE organizations (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL,
      plan text NOT NULL DEFAULT 'free', created_at timestamptz NOT NULL DEFAULT now(), digest_sent_at timestamptz,
      admin_user_id uuid, join_code text UNIQUE);
    CREATE TABLE users (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), email text NOT NULL UNIQUE,
      organization_id uuid NOT NULL REFERENCES organizations(id), google_id text UNIQUE,
      created_at timestamptz NOT NULL DEFAULT now(), digest_opt_out boolean NOT NULL DEFAULT false);
    CREATE TABLE devices (id text PRIMARY KEY, user_id uuid REFERENCES users(id),
      organization_id uuid REFERENCES organizations(id), claimed_at timestamptz, max_claim_epoch uuid NOT NULL DEFAULT gen_random_uuid(),
      created_at timestamptz NOT NULL DEFAULT now());
`);
    return pg;
  } catch (error) {
    await pg.close();
    throw error;
  }
}

test("a fresh database applies the challenge migration; parallel first sign-ins reuse one account", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  await pg.apply("0012_apple_sign_in_challenges");
  const store = createAppleSignInStore(pg.database);
  const a = "test-device-a", b = "test-device-b";
  const [first, second] = await Promise.all([store.issueChallenge(a), store.issueChallenge(b)]);
  assert.ok(isAppleNonce(first) && isAppleNonce(second));
  assert.notEqual(first, second);
  const [linkedA, linkedB] = await Promise.all([
    store.linkDevice(a, first, identity(first)),
    store.linkDevice(b, second, identity(second)),
  ]);
  assert.ok(linkedA);
  assert.deepEqual(linkedA, linkedB);
  assert.equal((await pg.client`SELECT id FROM organizations`).length, 1);
  assert.equal((await pg.client`SELECT id FROM users`).length, 1);
  const claims = await pg.client`SELECT user_id FROM devices ORDER BY id`;
  assert.deepEqual(claims.map((r) => r.user_id), [linkedA.userId, linkedA.userId]);
});

test("a populated device claim survives migration; challenge expiry and ownership are enforced", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  const email = "existing@example.test";
  const [{ id: org }] = await pg.client`INSERT INTO organizations (name) VALUES ('Existing') RETURNING id`;
  const [{ id: user }] = await pg.client`INSERT INTO users (email, organization_id) VALUES (${email}, ${org}) RETURNING id`;
  const device = "existing-device";
  await pg.client`INSERT INTO devices (id, user_id, organization_id) VALUES (${device}, ${user}, ${org})`;
  await pg.apply("0012_apple_sign_in_challenges");
  const store = createAppleSignInStore(pg.database);
  const before = await pg.client`SELECT user_id, organization_id FROM devices WHERE id=${device}`;
  assert.deepEqual([...before], [{ user_id: user, organization_id: org }]);

  const expired = await store.issueChallenge(device);
  await pg.client`UPDATE apple_sign_in_challenges SET expires_at=now() - interval '1 second' WHERE device_id=${device}`;
  assert.equal(await store.linkDevice(device, expired, identity(expired, email)), null);
  const nonce = await store.issueChallenge(device);
  assert.equal(await store.linkDevice("other-device", nonce, identity(nonce, email)), null);
  const outcomes = await Promise.all([
    store.linkDevice(device, nonce, identity(nonce, email)),
    store.linkDevice(device, nonce, identity(nonce, email)),
  ]);
  assert.equal(outcomes.filter(Boolean).length, 1);
  assert.deepEqual(outcomes.find(Boolean), { userId: user, organizationId: org, email });
});

test("device claim revisions remain monotonic through account reassignment and return", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  const [{ id: org }] = await pg.client`INSERT INTO organizations (name) VALUES ('Synthetic') RETURNING id`;
  const [a, b] = await pg.client`INSERT INTO users (email, organization_id) VALUES ('owner-a@example.test', ${org}), ('owner-b@example.test', ${org}) RETURNING id`;
  const device = "same-synthetic-device";
  await writeDeviceClaim(pg.database, device, a.id, org);
  // Put the saved revision ahead of the wall clock to make the no-rollback case deterministic.
  const [original] = await pg.client`UPDATE devices SET claimed_at=clock_timestamp() + interval '1 day' WHERE id=${device}
    RETURNING (extract(epoch FROM claimed_at) * 1000000)::bigint::text AS revision`;
  const read = async () => {
    const [row] = await pg.client`SELECT user_id, (extract(epoch FROM claimed_at) * 1000000)::bigint::text AS revision FROM devices WHERE id=${device}`;
    return row;
  };
  await writeDeviceClaim(pg.database, device, b.id, org);
  assert.deepEqual(await read(), { user_id: b.id, revision: String(BigInt(original.revision) + 1n) });
  await writeDeviceClaim(pg.database, device, a.id, org);
  assert.deepEqual(await read(), { user_id: a.id, revision: String(BigInt(original.revision) + 2n) });
});
