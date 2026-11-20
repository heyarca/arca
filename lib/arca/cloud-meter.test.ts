import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { eq } from "drizzle-orm";
import { drizzle } from "drizzle-orm/postgres-js";
import { NextRequest } from "next/server";
import postgres from "postgres";

import { POST as enroll } from "../../app/api/arca/cloud/enroll/route.ts";
import { POST as linkDevice } from "../../app/api/arca/device/link/route.ts";
import { GET as me } from "../../app/api/arca/me/route.ts";
import { POST as transcribe } from "../../app/api/arca/transcribe/route.ts";
import { signGrant } from "../beta.ts";
import { authorizeInvite, enrollmentEmail, inviteCode } from "../cloud.ts";
import { issueDeviceToken } from "./device.ts";
import { enrollDevice } from "./enrollments.ts";
import { AudioPreflightError } from "./canonical-audio.ts";
import { dispatchMeteredAudio } from "./metered-audio.ts";
import { admitInviteTranscription, checkChatCap } from "./monthly-limits.ts";
import { authorizeProvider, issueProviderGrant } from "./provider-grants.ts";
import { PLAN_LIMITS } from "./plans.ts";
import { reserveQuota } from "./quota.ts";
import { issueSession } from "./session.ts";
import { finishUsageAttempt } from "./usage.ts";
import { reserveCloudUsage } from "../cloud-meter.ts";
import { db } from "../db/client.ts";
import { withTransactionLock } from "../db/lock.ts";
import * as schema from "../db/schema.ts";

// Always create a private disposable cluster. Never accept an environment URL.
const env = { PATH: process.env.PATH ?? "/usr/bin:/bin", LC_ALL: "C", NODE_ENV: "test" as const };
const state = mkdtempSync("/tmp/arca-meter-");
const data = join(state, "data");
let started = false;
let peer: ReturnType<typeof postgres> | undefined;
let database: NonNullable<ReturnType<typeof db>>;
let independent: typeof database;

before(async () => {
  // Process setup ignores provider/account secrets and all PG* settings.
  for (const name of Object.keys(process.env)) {
    if (/^(PG|ARCA_|DATABASE_URL)/.test(name)) delete process.env[name];
  }
  const missing = await reserveCloudUsage("no-db@example.test", "chat");
  assert.equal("response" in missing && missing.response.status, 503);
  const listener = createServer();
  await new Promise<void>((resolve, reject) => listener.once("error", reject).listen(0, "127.0.0.1", resolve));
  const address = listener.address();
  assert.ok(address && typeof address === "object");
  await new Promise<void>((resolve, reject) => listener.close((err) => err ? reject(err) : resolve()));
  const pg = (command: string, args: string[]) => execFileSync(command, args, { env, cwd: state, stdio: "pipe" });
  const passFile = join(state, "password");
  const { writeFileSync } = await import("node:fs");
  const password = randomUUID();
  writeFileSync(passFile, password + "\n", { mode: 0o600 });
  pg("initdb", ["-D", data, "-U", "meter_test", "--auth-local=trust", "--auth-host=scram-sha-256", "--pwfile", passFile, "--no-locale"]);
  pg("pg_ctl", ["-D", data, "-l", join(state, "pg.log"), "-o", `-h 127.0.0.1 -k ${state} -p ${address.port}`, "-w", "start"]);
  started = true;
  process.env.DATABASE_URL = `postgres://meter_test:${password}@127.0.0.1:${address.port}/postgres?connect_timeout=3`;
  process.env.ARCA_CAP_CHAT_TURNS = "1";
  process.env.ARCA_CAP_TRANSCRIBE_MINUTES = "1";
  const raw = postgres(process.env.DATABASE_URL, { prepare: false, max: 1, onnotice() {} });
  peer = raw;
  independent = drizzle(raw, { schema });
  database = db()!;
  for (const name of ["0000_aromatic_shen", "0001_married_namora", "0003_dashing_tattoo", "0004_traction_events", "0007_kpi_events", "0009_arca_max", "0010_cloud_enrollments", "0014_private_service_tables"]) {
    const file = new URL(`../../drizzle/${name}.sql`, import.meta.url);
    await raw.unsafe(readFileSync(file, "utf8")).simple();
  }
});

after(async () => {
  await database?.$client.end();
  await peer?.end();
  if (started) execFileSync("pg_ctl", ["-D", data, "-m", "fast", "-w", "stop"], { env, cwd: state, stdio: "pipe" });
  rmSync(state, { recursive: true, force: true });
});

test("scoped provider issuance and admission require migration 0013", async () => {
  process.env.ARCA_DEVICE_SECRET = "local-synthetic-d1";
  process.env.ARCA_BETA_SIGNING_SECRET = "local-synthetic-grant";
  const caller = issueDeviceToken();
  const wire = `m1-${Buffer.from(caller.deviceId).toString("hex")}-free@arca.device`;
  const grant = signGrant(wire, 1, "metered-provider");
  const header = { "x-api-key": inviteCode(grant.email, grant.exp, grant.sig) };
  const auth = authorizeProvider(new Request("http://localhost", { headers: header }));
  assert.ok(auth?.binding);
  await assert.rejects(() => issueProviderGrant(caller.deviceId, 1));
  const unavailable = await reserveCloudUsage(auth, "transcribe");
  assert.equal("response" in unavailable && unavailable.response.status, 503);
  const file = new URL("../../drizzle/0013_max_runner_credentials.sql", import.meta.url);
  await peer!.unsafe(readFileSync(file, "utf8")).simple();
});

test("chat reservation is visible across independent postgres.js connections; failures release only the monthly turn", async () => {
  const email = "chat@example.test";
  const owner = `email:${email}`;
  const model = "turn:synthetic";
  const request = () => reserveCloudUsage(email, "chat", { model, checkMonthly: (tx, o, now) => checkChatCap(tx, o, now, true) });
  let enteredLock!: () => void;
  let releaseLock!: () => void;
  const entered = new Promise<void>((resolve) => { enteredLock = resolve; });
  const exiting = new Promise<void>((resolve) => { releaseLock = resolve; });
  const peerWrite = withTransactionLock(independent, `arca:cloud-usage:chat:${owner}`, async (tx) => {
    enteredLock();
    await exiting;
    await tx.insert(schema.usageEvents).values({ owner, kind: "chat", model, ok: true });
  });
  await entered;
  const pending = request();
  releaseLock();
  await peerWrite;
  const denied = await pending;
  assert.ok("response" in denied);
  assert.equal(denied.response.headers.get("x-arca-limit"), "chat_monthly_cap");
  assert.match(await denied.response.text(), /message_stop/);

  const fresh = "chat-failure@example.test";
  const first = await reserveCloudUsage(fresh, "chat", { model });
  assert.ok("attempt" in first);
  const blocked = await reserveCloudUsage(fresh, "chat", { model, checkMonthly: (tx, o, now) => checkChatCap(tx, o, now, false) });
  assert.ok("response" in blocked);
  assert.equal(await finishUsageAttempt(first.attempt, { ok: false, error: "synthetic upstream failure" }), true);
  assert.equal(await finishUsageAttempt(first.attempt, { ok: true }), false);
  const next = await reserveCloudUsage(fresh, "chat", { model, checkMonthly: (tx, o, now) => checkChatCap(tx, o, now, false) });
  assert.ok("attempt" in next);
  assert.equal(await finishUsageAttempt(next.attempt, { ok: true }), true);
  const rows = await database.select().from(schema.usageEvents).where(eq(schema.usageEvents.owner, `email:${fresh}`));
  assert.equal(rows.length, 2);
  assert.equal(rows.filter((row) => row.ok).length, 1);
});

test("failed transcription attempts count toward the short-window brake and do not accrue duration", async () => {
  const email = "stt@example.test";
  const submissions = await Promise.all(Array.from({ length: 45 }, () => reserveCloudUsage(email, "transcribe")));
  const admitted = submissions.filter((entry) => "attempt" in entry);
  const rejected = submissions.filter((entry) => "response" in entry);
  assert.equal(admitted.length, 40);
  assert.ok(rejected.every(({ response }) => response.status === 429));
  await Promise.all(admitted.map(({ attempt }) => finishUsageAttempt(attempt, { ok: false, error: "upstream HTTP 503" })));
  const next = await reserveCloudUsage(email, "transcribe");
  assert.equal("response" in next && next.response.status, 429);
  const rows = await database.select().from(schema.usageEvents).where(eq(schema.usageEvents.owner, `email:${email}`));
  assert.equal(rows.length, 40);
  assert.ok(rows.every((row) => !row.ok && row.audioSeconds == null));
});

test("monthly transcribe cap includes finalized measured usage and preserves 402 fallback", async () => {
  const email = "duration@example.test";
  const one = await reserveCloudUsage(email, "transcribe");
  assert.ok("attempt" in one);
  await finishUsageAttempt(one.attempt, { ok: true, audioSeconds: 60 });
  const denied = await admitInviteTranscription({ email }, "fixture");
  assert.ok("response" in denied);
  assert.equal(denied.response.status, 402);
  assert.equal((await denied.response.json()).error.code, "transcribe_monthly_cap");
});

test("prospective seconds include pending holds and dispatches only normalized audio", async () => {
  const invite = { email: "prospective@example.test" };
  const file = new File(["input"], "fixture.m4a");
  const canonical = new File(["synthetic canonical fixture"], "clip.wav", { type: "audio/wav" });
  const signal = AbortSignal.timeout(15_000);
  const create = async () => {
    const admission = await admitInviteTranscription(invite, "fixture");
    assert.ok("attempt" in admission);
    return admission;
  };
  const [one, two] = await Promise.all([create(), create()]);
  let entered!: () => void;
  let release!: () => void;
  const dispatched = new Promise<void>((resolve) => { entered = resolve; });
  const complete = new Promise<void>((resolve) => { release = resolve; });
  const normalize = async () => ({ file: canonical, seconds: 40 });
  const run = (admission: typeof one, dispatch: (audio: File) => Promise<{ ok: boolean; status?: number }>) =>
    dispatchMeteredAudio({ file, signal, invite, ...admission, normalize, dispatch });
  const first = run(one, async (audio) => {
    assert.equal(audio, canonical);
    entered();
    await complete;
    return { ok: false, status: 400 };
  });
  await Promise.race([dispatched, first.then(() => assert.fail("provider never dispatched"))]);
  try {
    const denied = await run(two, async () => assert.fail("pending seconds must prevent dispatch"));
    assert.equal("response" in denied && denied.response.status, 402);
  } finally { release(); }
  await first;
  const three = await create();
  const charged = await run(three, async () => ({ ok: true }));
  assert.ok("result" in charged && charged.result.ok);
  const four = await create();
  await assert.rejects(() => dispatchMeteredAudio({
    file, signal, invite, ...four, normalize: async () => ({ file: canonical, seconds: 20 }),
    dispatch: async () => { throw new Error("synthetic unknown upstream outcome"); },
  }));
  const denied = await admitInviteTranscription(invite, "fixture");
  assert.equal("response" in denied && denied.response.status, 402);
  const rows = await database.select().from(schema.usageEvents).where(eq(schema.usageEvents.owner, `email:${invite.email}`));
  assert.equal(rows.length, 4);
  assert.equal(rows.filter((row) => row.ok)[0]?.audioSeconds, 40);
  assert.equal(rows.filter((row) => !row.ok && row.audioSeconds != null)[0]?.audioSeconds, 20);
});

test("an unmeasurable clip consumes an attempt but cannot dispatch", async () => {
  const invite = { email: "bad-media@example.test" };
  const admission = await admitInviteTranscription(invite, "fixture");
  assert.ok("attempt" in admission);
  const denied = await dispatchMeteredAudio({
    file: new File(["invalid"], "fixture"), signal: new AbortController().signal, invite, ...admission,
    normalize: async () => { throw new AudioPreflightError(415); },
    dispatch: async () => assert.fail("unmeasurable audio must not dispatch"),
  });
  assert.equal("response" in denied && denied.response.status, 415);
  const [attempt] = await database.select().from(schema.usageEvents).where(eq(schema.usageEvents.id, admission.attempt.id));
  assert.equal(attempt.ok, false);
  assert.equal(attempt.audioSeconds, null);
});

test("each enrollment cap is enforced during concurrent admissions", async () => {
  const make = (deviceId: string, ip: string) => enrollDevice({ deviceId, ip, ipPepper: "synthetic", platform: "test", perDayLimit: 3, perIpLimit: 2 });
  const byIp = await Promise.all(Array.from({ length: 5 }, (_, i) => make(`example-a-${i}`, "192.0.2.1")));
  assert.equal(byIp.filter((entry) => entry === "admit").length, 2);
  assert.equal(byIp.filter((entry) => entry === "ip_limited").length, 3);
  const global = await Promise.all(Array.from({ length: 5 }, (_, i) => make(`example-b-${i}`, `192.0.2.${20 + i}`)));
  assert.equal(global.filter((entry) => entry === "admit").length, 1);
  assert.equal(global.filter((entry) => entry === "day_limited").length, 4);
});

test("chat, transcribe and delegate share one device allowance", async () => {
  const identity = { kind: "device" as const, deviceId: "mixed-routes" };
  const kinds = ["chat", "transcribe", "delegate"] as const;
  const requests = await Promise.all(Array.from({ length: 15 }, (_, i) => reserveQuota(identity, { kind: kinds[i % kinds.length] })));
  assert.equal(requests.filter((entry) => "attempt" in entry).length, 10);
  assert.ok(requests.filter((entry) => "response" in entry).every(({ response }) => response.status === 429));
  const rows = await database.select().from(schema.usageEvents).where(eq(schema.usageEvents.deviceId, identity.deviceId));
  assert.deepEqual(new Set(rows.map(({ kind }) => kind)), new Set(kinds));
  assert.ok(rows.every(({ owner, organizationId }) => owner === null && organizationId === null));
});

const whoami = (headers?: HeadersInit) => me(new NextRequest("http://arca.test/api/arca/me", { headers }));
const requestDeviceLink = (headers: HeadersInit, deviceToken: string) => linkDevice(new NextRequest("http://arca.test/api/arca/device/link", {
  method: "POST", headers, body: JSON.stringify({ deviceToken }),
}));

function requestTranscription(headers: HeadersInit) {
  const form = new FormData();
  form.set("file", new File(["mock audio"], "synthetic.mp3", { type: "audio/mpeg" }));
  return transcribe(new NextRequest("http://arca.test/api/arca/transcribe", { method: "POST", headers, body: form }));
}

test("a pre-move session reads and spends only in the current organization", async (t) => {
  process.env.ARCA_SESSION_SECRET = "local-synthetic-session";
  process.env.ARCA_DEVICE_SECRET = "local-synthetic-device";
  process.env.OPENAI_API_KEY = "local-synthetic-provider";
  const provider = t.mock.method(globalThis, "fetch", async () => Response.json({ text: "synthetic" }));
  const [previous, current] = await peer!`INSERT INTO organizations (name, plan)
    VALUES ('Previous fixture', 'free'), ('Current fixture', 'pro') RETURNING id`;
  const [mover, remaining] = await peer!`INSERT INTO users (email, organization_id)
    VALUES ('mover@example.test', ${previous.id}), ('remaining@example.test', ${previous.id}) RETURNING id, email`;
  const beforeMove = await issueSession({ userId: mover.id, organizationId: previous.id, email: mover.email });
  const stays = await issueSession({ userId: remaining.id, organizationId: previous.id, email: remaining.email });
  const cookie = { cookie: `arca_session=${beforeMove}` };
  const bearer = { authorization: `Bearer ${beforeMove}` };
  const unclaimed = issueDeviceToken();
  const claimed = issueDeviceToken();
  const moverDevice = issueDeviceToken();
  await peer!`INSERT INTO devices (id, user_id, organization_id, claimed_at) VALUES
    (${claimed.deviceId}, ${remaining.id}, ${previous.id}, now()),
    (${moverDevice.deviceId}, ${mover.id}, ${previous.id}, now())`;

  const fixtures = [[previous.id, [3600]], [current.id, [7200, 3600]]] as const;
  await database.insert(schema.usageEvents).values(fixtures.flatMap(([organizationId, recordings]) =>
    Array.from({ length: PLAN_LIMITS.free.requestsPerMinute }, (_, i) => ({
      organizationId, kind: i < recordings.length ? "transcribe" as const : "chat" as const,
      audioSeconds: recordings[i] ?? null, ok: true,
    })),
  ));
  assert.equal((await requestTranscription(bearer)).status, 429);
  assert.equal(provider.mock.callCount(), 0);

  await peer!`UPDATE users SET organization_id = ${current.id} WHERE id = ${mover.id}`;
  const profile = await whoami(cookie);
  assert.equal(profile.status, 200);
  assert.deepEqual(await profile.json(), {
    linked: true, userId: mover.id, email: mover.email, organizationId: current.id,
    stats: { sessionCount: 2, audioHours: 3 },
  });
  assert.equal((await requestTranscription(bearer)).status, 200);
  assert.equal(provider.mock.callCount(), 1);
  const debits = await peer!`SELECT organization_id, ok FROM usage_events WHERE user_id = ${mover.id}`;
  assert.deepEqual([...debits], [{ organization_id: current.id, ok: true }]);

  const other = await whoami({ cookie: `arca_session=${stays}` });
  assert.equal(other.status, 200);
  assert.equal((await other.json()).organizationId, previous.id);
  assert.equal((await whoami({ ...cookie, "x-arca-device": claimed.token })).status, 403);
  const deviceOnly = await whoami({ "x-arca-device": claimed.token });
  assert.equal(deviceOnly.status, 200);
  assert.equal((await deviceOnly.json()).organizationId, previous.id);
  assert.deepEqual(await (await whoami({ "x-arca-device": unclaimed.token })).json(), { linked: false, deviceId: unclaimed.deviceId });

  // A signed device whose DB claim still names the previous org cannot read it.
  const moverDeviceHeaders = { "x-arca-device": moverDevice.token };
  assert.equal((await whoami(moverDeviceHeaders)).status, 403);
  assert.equal((await whoami({ ...cookie, ...moverDeviceHeaders })).status, 200);
  assert.equal((await requestDeviceLink(cookie, moverDevice.token)).status, 200);
  const [persisted] = await peer!`SELECT user_id, organization_id FROM devices WHERE id = ${moverDevice.deviceId}`;
  assert.deepEqual(persisted, { user_id: mover.id, organization_id: current.id });
  const currentDevice = await whoami(moverDeviceHeaders);
  assert.equal(currentDevice.status, 200);
  assert.equal((await currentDevice.json()).organizationId, current.id);
});

test("membership absence and lookup errors do not downgrade a signed session to a device or invite", async (t) => {
  process.env.ARCA_SESSION_SECRET = "local-synthetic-session";
  process.env.ARCA_DEVICE_SECRET = "local-synthetic-device";
  process.env.ARCA_BETA_SIGNING_SECRET = "local-synthetic-grant";
  process.env.OPENAI_API_KEY = "local-synthetic-provider";
  const provider = t.mock.method(globalThis, "fetch", async () => assert.fail("must not dispatch without verified membership"));
  const [{ id: organizationId }] = await peer!`INSERT INTO organizations (name) VALUES ('Lookup fixture') RETURNING id`;
  const [{ id: userId, email }] = await peer!`INSERT INTO users (email, organization_id)
    VALUES ('lookup@example.test', ${organizationId}) RETURNING id, email`;
  const active = await issueSession({ userId, organizationId, email });
  const missing = await issueSession({ userId: randomUUID(), organizationId, email });
  const grant = signGrant("membership-fallback@example.test");
  const credentials = (session: string) => ({
    authorization: `Bearer ${session}`, "x-arca-device": issueDeviceToken().token,
    "x-api-key": inviteCode(grant.email, grant.exp, grant.sig),
  });
  assert.ok(authorizeProvider(new Request("http://arca.test", { headers: credentials(missing) })));
  const tally = async () => (await peer!`SELECT count(*)::int AS n FROM usage_events`)[0].n;
  const before = await tally();
  const unclaimed = issueDeviceToken();
  assert.equal((await whoami(credentials(missing))).status, 401);
  assert.equal((await requestTranscription(credentials(missing))).status, 401);
  assert.equal((await requestDeviceLink(credentials(missing), unclaimed.token)).status, 401);

  // Inject a PostgreSQL lookup error while keeping existing orgs and usage FKs intact.
  await peer!`ALTER TABLE users RENAME TO unavailable_fixture_users`;
  try {
    assert.equal((await whoami({ authorization: `Bearer ${active}` })).status, 503);
    assert.equal((await requestTranscription(credentials(active))).status, 503);
    assert.equal((await requestDeviceLink(credentials(active), unclaimed.token)).status, 503);
  } finally {
    await peer!`ALTER TABLE unavailable_fixture_users RENAME TO users`;
  }
  assert.equal(provider.mock.callCount(), 0);
  assert.equal(await tally(), before);
  assert.equal((await peer!`SELECT id FROM devices WHERE id = ${unclaimed.deviceId}`).length, 0);
});

test("enrollment preserves the proof-bound ledger and declines legacy reassignment", async () => {
  process.env.ARCA_DEVICE_SECRET = "local-synthetic-d1";
  process.env.ARCA_BETA_SIGNING_SECRET = "local-synthetic-grant";
  const caller = issueDeviceToken();
  const make = (deviceId: string, d1?: string, grant?: string) => enroll(new Request("http://localhost/api/arca/cloud/enroll", {
    method: "POST",
    headers: {
      "content-type": "application/json", "x-real-ip": "192.0.2.99",
      ...(d1 ? { "x-arca-device": d1 } : {}), ...(grant ? { "x-api-key": grant } : {}),
    },
    body: JSON.stringify({ deviceId, platform: "test" }),
  }));
  assert.equal((await make("legacy-client")).status, 426);
  const first = await make("legacy-client", caller.token);
  assert.equal(first.status, 200);
  const issued = await first.json();
  const source = (code: string) => new Request("http://localhost", { headers: { "x-api-key": code } });
  assert.equal(authorizeProvider(source(issued.code))?.email, enrollmentEmail(caller.deviceId));
  assert.equal(authorizeInvite(source(issued.code)), null, "provider grant is not a general invite or download credential");
  const renewal = await make("other-local-id", caller.token, issued.code);
  assert.equal(renewal.status, 200);
  assert.equal((await renewal.json()).email, issued.email);
  const old = signGrant("dev-legacy-client@arca.device");
  const recovery = await make("legacy-client", caller.token, inviteCode(old.email, old.exp, old.sig));
  assert.equal(recovery.status, 409);
});

test("scoped paid grants bind current claim and plan, and renewal preserves one ledger", async () => {
  const caller = issueDeviceToken();
  const [{ id: orgId }] = await peer!`insert into organizations (name, plan) values ('synthetic', 'pro') returning id`;
  const [{ id: userId, email }] = await peer!`insert into users (email, organization_id) values ('paid@example.test', ${orgId}) returning id, email`;
  const [{ id: otherOrg }] = await peer!`insert into organizations (name, plan) values ('other synthetic', 'pro') returning id`;
  const [{ id: otherUser }] = await peer!`insert into users (email, organization_id) values ('other@example.test', ${otherOrg}) returning id`;
  const sameClaimTime = "2026-11-18T00:00:00Z";
  await peer!`insert into devices (id, user_id, organization_id, claimed_at)
    values (${caller.deviceId}, ${userId}, ${orgId}, ${sameClaimTime}::timestamptz)`;
  const encode = async () => {
    const grant = await issueProviderGrant(caller.deviceId, 1);
    return new Request("http://localhost", { headers: { "x-api-key": inviteCode(grant.email, grant.exp, grant.sig) } });
  };
  const original = await encode();
  const bound = authorizeProvider(original);
  assert.ok(bound?.binding);
  assert.equal(authorizeInvite(original), null);
  const legacy = "dev-legacy@arca.device";
  await database.insert(schema.usageEvents).values([bound.email, legacy, email].map((e) => ({ owner: `email:${e}`, kind: "transcribe", audioSeconds: 60, ok: true } as const)));
  const request = (auth: string | NonNullable<ReturnType<typeof authorizeProvider>>) =>
    admitInviteTranscription(typeof auth === "string" ? { email: auth } : auth, "fixture");
  assert.ok("response" in await request(legacy));
  assert.ok("attempt" in await request(bound));
  assert.ok("attempt" in await request(email));
  await peer!`update devices set user_id = ${otherUser}, organization_id = ${otherOrg}, claimed_at = ${sameClaimTime}::timestamptz where id = ${caller.deviceId}`;
  const stale = await request(bound);
  assert.equal("response" in stale && stale.response.status, 401);
  await peer!`update devices set user_id = ${userId}, organization_id = ${orgId}, claimed_at = ${sameClaimTime}::timestamptz where id = ${caller.deviceId}`;
  const stillStale = await request(bound);
  assert.equal("response" in stillStale && stillStale.response.status, 401, "A → B → A must not restore the first A grant");
  const renewed = authorizeProvider(await encode());
  assert.ok(renewed?.binding && renewed.email === bound.email);
  assert.notEqual(renewed.binding.tag, bound.binding.tag);
  assert.ok("attempt" in await request(renewed));
  const rows = await database.select({ owner: schema.usageEvents.owner }).from(schema.usageEvents)
    .where(eq(schema.usageEvents.owner, `email:${bound.email}`));
  assert.equal(rows.length, 3, "original and renewed grants share the same ledger, and denials add no rows");
  await peer!`update organizations set plan = 'free' where id = ${orgId}`;
  const downgraded = await request(renewed);
  assert.equal("response" in downgraded && downgraded.response.status, 402);
});
