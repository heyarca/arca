import { test } from "node:test";
import assert from "node:assert/strict";
import { startTestPostgres } from "../db/test-postgres.ts";
import { createAppleSignInStore, identityFromClaims, isAppleNonce } from "./apple.ts";
import { initializeDeviceUser, promoteDeviceClaim, writeDeviceClaim } from "./identity.ts";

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
      organization_id uuid REFERENCES organizations(id), claimed_at timestamptz,
      created_at timestamptz NOT NULL DEFAULT now());
`);
    await pg.apply("0009_arca_max");
    await pg.apply("0013_max_runner_credentials");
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
  assert.ok(linkedA && linkedB);
  assert.deepEqual(linkedA.account, linkedB.account);
  assert.notEqual(linkedA.claim.epoch, linkedB.claim.epoch);
  assert.equal((await pg.client`SELECT id FROM organizations`).length, 1);
  assert.equal((await pg.client`SELECT id FROM users`).length, 1);
  const claims = await pg.client`SELECT user_id FROM devices ORDER BY id`;
  assert.deepEqual(claims.map((r) => r.user_id), [linkedA.account.userId, linkedA.account.userId]);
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
  assert.deepEqual(outcomes.find(Boolean)?.account, { userId: user, organizationId: org, email });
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

/** Check that the competing transaction actually reached the device-row lock. */
async function waitForDeviceLock(pg: Awaited<ReturnType<typeof fixtures>>) {
  for (let n = 0; n < 100; n++) {
    const blocked = await pg.client`SELECT 1 FROM pg_stat_activity
      WHERE wait_event_type = 'Lock' AND query LIKE '%"devices"%'`;
    if (blocked.length) return;
    await new Promise((done) => setTimeout(done, 10));
  }
  assert.fail("expected a transaction waiting on the device claim");
}

test("profile initialization cannot replace an in-flight real sign-in", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  const [{ id: org }] = await pg.client`INSERT INTO organizations (name) VALUES ('Verified') RETURNING id`;
  const [{ id: user }] = await pg.client`INSERT INTO users (email, organization_id) VALUES ('verified@example.test', ${org}) RETURNING id`;
  const device = "profile-sign-in-race";
  await pg.client`INSERT INTO devices (id) VALUES (${device})`;
  let profile: ReturnType<typeof initializeDeviceUser> | undefined;
  const claim = await pg.database.transaction(async (tx) => {
    const real = await writeDeviceClaim(tx, device, user, org);
    profile = initializeDeviceUser(pg.database, device);
    await waitForDeviceLock(pg);
    return real;
  });
  assert.deepEqual(await profile, { userId: user, claim: null });
  const [row] = await pg.client`SELECT user_id, max_claim_epoch AS epoch FROM devices WHERE id=${device}`;
  assert.deepEqual(row, { user_id: user, epoch: claim.epoch });
  assert.equal((await pg.client`SELECT id FROM users`).length, 1);
  assert.equal((await pg.client`SELECT id FROM organizations`).length, 1);
});

test("profile owner failures roll back and concurrent initialization creates one synthetic owner", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  const device = "parallel-profile-init";
  const first = await Promise.all([initializeDeviceUser(pg.database, device), initializeDeviceUser(pg.database, device)]);
  assert.equal(first[0].userId, first[1].userId);
  assert.equal(first.filter((item) => item.claim).length, 1);
  const [{ id: org }] = await pg.client`SELECT id FROM organizations`;
  await pg.client`INSERT INTO devices (id, organization_id) VALUES ('partial-claim-fixture', ${org})`;
  await assert.rejects(initializeDeviceUser(pg.database, "partial-claim-fixture"), /Incomplete device claim/);
  const [partial] = await pg.client`SELECT user_id, organization_id FROM devices WHERE id='partial-claim-fixture'`;
  assert.deepEqual(partial, { user_id: null, organization_id: org });
  assert.equal((await pg.client`SELECT id FROM users`).length, 1);
  assert.equal((await pg.client`SELECT id FROM organizations`).length, 1);
});

test("a PostgreSQL initialization error never leaves an anonymous claim or account", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  // Inject a write error after the device row has been reserved in the transaction.
  await pg.client.unsafe(`CREATE FUNCTION reject_fixture_organization() RETURNS trigger AS $$
    BEGIN RAISE EXCEPTION 'synthetic storage error'; END;
    $$ LANGUAGE plpgsql;
    CREATE TRIGGER deny_fixture_organization BEFORE INSERT ON organizations
      FOR EACH ROW EXECUTE FUNCTION reject_fixture_organization()`);
  await assert.rejects(initializeDeviceUser(pg.database, "synthetic-failed-initialization"), (error: Error) =>
    error.cause instanceof Error && error.cause.message === "synthetic storage error");
  assert.deepEqual([...(await pg.client`SELECT id FROM devices`)], []);
  assert.deepEqual([...(await pg.client`SELECT id FROM users`)], []);
  assert.deepEqual([...(await pg.client`SELECT id FROM organizations`)], []);
});

test("anonymous People and Brain rows move only under the current claim epoch", async (t) => {
  const pg = await fixtures();
  t.after(() => pg.close());
  await pg.apply("0003_dashing_tattoo");
  await pg.client.unsafe("CREATE TABLE commitments (user_id uuid NOT NULL)");
  await pg.apply("0008_people");
  const [{ id: org }] = await pg.client`INSERT INTO organizations (name) VALUES ('Synthetic') RETURNING id`;
  const [a, b] = await pg.client`INSERT INTO users (email, organization_id)
    VALUES ('claim-a@example.test', ${org}), ('claim-b@example.test', ${org}) RETURNING id`;
  const device = "same-device-for-anonymous-promotion", from = `device:${device}`;
  const ownerA = `user:${a.id}`, ownerB = `user:${b.id}`;
  await pg.client`INSERT INTO memory_entries (owner, text, kind) VALUES (${from}, 'anonymous-note', 'fact'), (${ownerA}, 'account-a-note', 'fact')`;
  await pg.client`INSERT INTO people (owner, slug, name) VALUES (${from}, 'synthetic-person', 'Synthetic person')`;
  const claimA = await writeDeviceClaim(pg.database, device, a.id, org);
  let latePromotion: ReturnType<typeof promoteDeviceClaim> | undefined;
  const claimB = await pg.database.transaction(async (tx) => {
    const live = await writeDeviceClaim(tx, device, b.id, org);
    latePromotion = promoteDeviceClaim(pg.database, claimA);
    await waitForDeviceLock(pg);
    return live;
  });
  assert.equal(await latePromotion, false);
  assert.equal((await pg.client`SELECT owner FROM memory_entries WHERE text='anonymous-note'`)[0].owner, from);
  assert.equal((await pg.client`SELECT owner FROM people WHERE slug='synthetic-person'`)[0].owner, from);
  assert.equal(await promoteDeviceClaim(pg.database, claimB), true);
  assert.equal((await pg.client`SELECT owner FROM memory_entries WHERE text='anonymous-note'`)[0].owner, ownerB);
  assert.equal((await pg.client`SELECT owner FROM memory_entries WHERE text='account-a-note'`)[0].owner, ownerA);
  assert.equal((await pg.client`SELECT owner FROM people WHERE slug='synthetic-person'`)[0].owner, ownerB);

  const claimAAgain = await writeDeviceClaim(pg.database, device, a.id, org);
  assert.notEqual(claimAAgain.epoch, claimA.epoch);
  assert.equal(await promoteDeviceClaim(pg.database, claimA), false);
});
