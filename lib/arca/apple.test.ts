import { test } from "node:test";
import assert from "node:assert/strict";

import { identityFromClaims } from "./apple.ts";
import { POST as complete } from "../../app/api/arca/auth/apple/route.ts";
import { POST as challenge } from "../../app/api/arca/auth/apple/challenge/route.ts";

const nonce = "A".repeat(43);
const claims = { sub: "synthetic-apple-subject", email: " Person@Example.test ", email_verified: "true", nonce };
const request = (body: string) => new Request("https://arca.example.test/apple", { method: "POST", body });

test("extracts verified email only from matching signed claims", () => {
  assert.deepEqual(identityFromClaims(claims, nonce), { email: "person@example.test", appleId: claims.sub });
  assert.equal(identityFromClaims({ ...claims, email_verified: true }, nonce).email, "person@example.test");
  assert.throws(() => identityFromClaims({ ...claims, nonce: undefined }, nonce));
  assert.throws(() => identityFromClaims({ ...claims, nonce: "B".repeat(43) }, nonce));
});

test("unverified or missing email or subject is refused", () => {
  assert.throws(() => identityFromClaims({ ...claims, email_verified: "false" }, nonce));
  assert.throws(() => identityFromClaims({ ...claims, email: null }, nonce));
  assert.throws(() => identityFromClaims({ ...claims, sub: undefined }, nonce));
});

test("malformed and null sign-in bodies are client errors", async () => {
  for (const body of ["null", "{", "[]", "{}", "false"]) {
    const response = await complete(request(body));
    assert.equal(response.status, 400);
    assert.deepEqual(await response.json(), { error: "bad_request" });
  }
});

test("old clients receive an upgrade response without verifying a credential", async () => {
  const response = await complete(request(JSON.stringify({ identityToken: "placeholder", device: "placeholder" })));
  assert.equal(response.status, 426);
  assert.equal((await response.json()).error, "client_upgrade_required");
});

test("both steps require device authentication", async () => {
  assert.equal((await challenge(request(""))).status, 401);
  assert.equal((await complete(request(JSON.stringify({ identityToken: "placeholder", nonce })))).status, 401);
});
