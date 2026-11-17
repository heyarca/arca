import { test } from "node:test";
import assert from "node:assert/strict";

import { identityFromClaims } from "./apple.ts";

test("verified Apple email becomes the account email", () => {
  assert.deepEqual(identityFromClaims({ sub: "001.abc", email: " Me@PrivateRelay.AppleID.com ", email_verified: "true" }),
    { email: "me@privaterelay.appleid.com", appleId: "001.abc" });
  assert.equal(identityFromClaims({ sub: "s", email: "a@b.c", email_verified: true }).email, "a@b.c");
});

test("unverified or missing email is refused", () => {
  assert.throws(() => identityFromClaims({ sub: "s", email: "a@b.c", email_verified: "false" }));
  assert.throws(() => identityFromClaims({ sub: "s", email_verified: true }));
  assert.throws(() => identityFromClaims({ email: "a@b.c", email_verified: true }));
});
