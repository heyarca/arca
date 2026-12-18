import { test } from "node:test";
import assert from "node:assert/strict";
import { privateCredentials } from "./private-credentials.ts";
import { issueSession, sessionFromRequest } from "./session.ts";

const req = new Request("https://arca.example.test/api/brain/entries");
const signed = { userId: "owner-a", organizationId: "org-a", email: "a@example.test" };
const A = { ...signed, plan: "free" as const };
const B = { userId: "owner-b", organizationId: "org-b", email: "b@example.test", plan: "free" as const };

test("same-owner credentials retain private access; conflicting owners fail closed", async () => {
  const both = { session: async () => signed, deviceId: () => "verified-device", account: async () => A };
  assert.deepEqual(await privateCredentials(req, both), { session: signed, deviceId: "verified-device", account: A });
  const conflict = await privateCredentials(req, { ...both, account: async () => B });
  assert.ok(conflict instanceof Response);
  assert.equal(conflict.status, 403);
  assert.deepEqual(await conflict.json(), { error: "account_identity_conflict" });
});

test("a session on another device is not invalidated and storage failure cannot fall back", async () => {
  const lookupFailure = { session: async () => signed, deviceId: () => "verified-device", account: async () => { throw new Error("synthetic lookup failure"); } };
  const failed = await privateCredentials(req, lookupFailure);
  assert.ok(failed instanceof Response);
  assert.equal(failed.status, 503);
  assert.deepEqual(await privateCredentials(req, { ...lookupFailure, deviceId: () => null }), { session: signed, deviceId: null, account: null });
  const pending = await privateCredentials(req, { ...lookupFailure, account: async () => null });
  assert.deepEqual(pending, { session: signed, deviceId: "verified-device", account: null });
});

test("a non-session authorization header does not hide a valid account cookie", async () => {
  process.env.ARCA_SESSION_SECRET = "local-synthetic-session-test-only";
  const token = await issueSession(signed);
  const combined = new Request(req.url, { headers: { authorization: "Bearer non-session-placeholder", cookie: `arca_session=${token}` } });
  assert.deepEqual(await sessionFromRequest(combined), signed);
  delete process.env.ARCA_SESSION_SECRET;
});
