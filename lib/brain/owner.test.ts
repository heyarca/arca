import { test } from "node:test";
import assert from "node:assert/strict";
import { resolveOwner } from "./owner.ts";

const request = new Request("https://arca.example.test/api/brain/entries");
const free = () => ({ email: "synthetic-legacy@arca.device" });
const none = { sessionUser: async () => null, deviceId: () => null, deviceUser: async () => null, invite: () => null };

test("an authenticated install grant alone cannot read persistent Brain state", async () => {
  assert.equal(await resolveOwner(request, { ...none, invite: free }), null);
  assert.equal(await resolveOwner(request, { ...none, deviceId: () => "verified-device", invite: free }), "device:verified-device");
});

test("session, device link and approved invite retain their documented scope", async () => {
  const personal = { ...none, deviceId: () => "verified-device", invite: () => ({ email: "invite@example.test" }) };
  assert.equal(await resolveOwner(request, personal), "email:invite@example.test");
  assert.equal(await resolveOwner(request, { ...personal, deviceUser: async () => "linked-user" }), "user:linked-user");
  assert.equal(await resolveOwner(request, { ...personal, deviceUser: async () => "linked-user", sessionUser: async () => "signed-user" }), "user:signed-user");
});
