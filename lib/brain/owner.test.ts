import { test } from "node:test";
import assert from "node:assert/strict";
import { resolveOwner } from "./owner.ts";
import { privateCredentials } from "../arca/private-credentials.ts";

const request = new Request("https://arca.example.test/api/brain/entries");
const free = () => ({ email: "synthetic-legacy@arca.device" });
const verify = { session: async () => null, deviceId: () => null, account: async () => null };
const signed = { userId: "signed-user", organizationId: "org-a", email: "a@example.test" };
const linked = { userId: "linked-user", organizationId: "org-b", email: "b@example.test", plan: "free" as const };

test("an authenticated install grant alone cannot read persistent Brain state", async () => {
  const denied = await resolveOwner(request, { resolve: (req) => privateCredentials(req, verify), invite: free });
  assert.ok(denied instanceof Response);
  assert.equal(denied.status, 401);
  const bound = { ...verify, deviceId: () => "verified-device" };
  assert.equal(await resolveOwner(request, { resolve: (req) => privateCredentials(req, bound), invite: free }), "device:verified-device");
});

test("session, device link and approved invite retain their scopes without silencing a conflict", async () => {
  const invite = () => ({ email: "invite@example.test" });
  const device = { ...verify, deviceId: () => "verified-device" };
  assert.equal(await resolveOwner(request, { resolve: (req) => privateCredentials(req, device), invite }), "email:invite@example.test");
  assert.equal(await resolveOwner(request, { resolve: (req) => privateCredentials(req, { ...device, account: async () => linked }), invite }), "user:linked-user");
  assert.equal(await resolveOwner(request, { resolve: (req) => privateCredentials(req, { ...verify, session: async () => signed }), invite }), "user:signed-user");
  const conflict = await resolveOwner(request, { resolve: (req) => privateCredentials(req, { ...device, session: async () => signed, account: async () => linked }), invite });
  assert.ok(conflict instanceof Response);
  assert.equal(conflict.status, 403);
});
