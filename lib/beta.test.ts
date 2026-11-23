import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import { test } from "node:test";

import { adminTokenOk, downloadLink, signGrant, verifyGrant } from "./beta.ts";

const SECRET = "test-beta-signing-secret";
const nowSeconds = () => Math.floor(Date.now() / 1000);

function withEnv<T>(vars: Record<string, string | undefined>, run: () => T): T {
  const saved: Record<string, string | undefined> = {};
  for (const [name, value] of Object.entries(vars)) {
    saved[name] = process.env[name];
    if (value === undefined) delete process.env[name];
    else process.env[name] = value;
  }
  try {
    return run();
  } finally {
    for (const [name, value] of Object.entries(saved)) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
}

test("beta grants: a signed invite verifies, and its email is normalised", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    const grant = signGrant("  Me@TheZoneBio.com ", 14);
    assert.equal(grant.email, "me@thezonebio.com");
    assert.ok(grant.exp > nowSeconds(), "expiry is in the future");
    assert.equal(verifyGrant(grant.email, grant.exp, grant.sig), true);
    // The lower-cased email is what the signature covers, so casing must not matter.
    assert.equal(verifyGrant("ME@THEZONEBIO.COM", grant.exp, grant.sig), true);
  });
});

test("beta grants: tampered email, expiry, signature and missing fields are refused", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    const grant = signGrant("tester@example.com", 14);

    assert.equal(verifyGrant("other@example.com", grant.exp, grant.sig), false);
    assert.equal(verifyGrant(grant.email, grant.exp + 1, grant.sig), false);
    const flipped = grant.sig.slice(0, -1) + (grant.sig.at(-1) === "A" ? "B" : "A");
    assert.equal(verifyGrant(grant.email, grant.exp, flipped), false);
    // A truncated signature must be refused, not throw inside timingSafeEqual.
    assert.equal(verifyGrant(grant.email, grant.exp, grant.sig.slice(0, 8)), false);

    assert.equal(verifyGrant("", grant.exp, grant.sig), false);
    assert.equal(verifyGrant(grant.email, 0, grant.sig), false);
    assert.equal(verifyGrant(grant.email, grant.exp, ""), false);
  });
});

test("beta grants: a correctly signed but expired grant is refused", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    // Sign the wire payload (`email|exp`) directly so the signature is valid
    // and only the expiry is wrong — this also pins the payload format.
    const past = nowSeconds() - 60;
    const sig = createHmac("sha256", SECRET).update(`tester@example.com|${past}`).digest("base64url");
    assert.equal(verifyGrant("tester@example.com", past, sig), false);

    const future = nowSeconds() + 60;
    const futureSig = createHmac("sha256", SECRET).update(`tester@example.com|${future}`).digest("base64url");
    assert.equal(verifyGrant("tester@example.com", future, futureSig), true);
  });
});

test("beta grants: invite and metered-provider signatures never cross audiences", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    const invite = signGrant("m1-deadbeef-free@arca.device", 14, "invite");
    const provider = signGrant("m1-deadbeef-free@arca.device", 14, "metered-provider");

    assert.notEqual(invite.sig, provider.sig, "audiences use different HMAC keys");
    assert.equal(verifyGrant(invite.email, invite.exp, invite.sig, "invite"), true);
    assert.equal(verifyGrant(provider.email, provider.exp, provider.sig, "metered-provider"), true);
    assert.equal(verifyGrant(invite.email, invite.exp, invite.sig, "metered-provider"), false);
    assert.equal(verifyGrant(provider.email, provider.exp, provider.sig, "invite"), false);
  });
});

test("beta grants: rotating the signing secret revokes old links", () => {
  const grant = withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => signGrant("tester@example.com", 14));
  withEnv({ ARCA_BETA_SIGNING_SECRET: "rotated-secret" }, () => {
    assert.equal(verifyGrant(grant.email, grant.exp, grant.sig), false);
  });
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    assert.equal(verifyGrant(grant.email, grant.exp, grant.sig), true);
  });
});

test("beta grants: signing without a configured secret throws so the route can answer 403", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: undefined }, () => {
    assert.throws(() => signGrant("tester@example.com"), /ARCA_BETA_SIGNING_SECRET is not set/);
    assert.throws(() => verifyGrant("tester@example.com", nowSeconds() + 60, "sig"), /ARCA_BETA_SIGNING_SECRET is not set/);
  });
});

test("beta grants: the download link carries a signature that verifies from its own query string", () => {
  withEnv({ ARCA_BETA_SIGNING_SECRET: SECRET }, () => {
    const link = downloadLink("https://arca.example", signGrant("Tester@Example.com", 14));
    const url = new URL(link);
    assert.equal(url.pathname, "/api/arca/beta/download");
    assert.equal(url.searchParams.get("e"), "tester@example.com");

    const email = url.searchParams.get("e") ?? "";
    const exp = Number(url.searchParams.get("x") ?? 0);
    const sig = url.searchParams.get("s") ?? "";
    assert.equal(verifyGrant(email, exp, sig), true);
  });
});

test("admin token: absent secret, absent candidate or a mismatch is refused without throwing", () => {
  withEnv({ ARCA_ADMIN_TOKEN: undefined }, () => {
    assert.equal(adminTokenOk("anything"), false);
  });
  withEnv({ ARCA_ADMIN_TOKEN: "s3cret-token" }, () => {
    assert.equal(adminTokenOk(null), false);
    assert.equal(adminTokenOk(undefined), false);
    assert.equal(adminTokenOk(""), false);
    assert.equal(adminTokenOk("s3cret-toke"), false);
    assert.equal(adminTokenOk("s3cret-token-longer"), false);
    assert.equal(adminTokenOk("s3cret-token"), true);
  });
});
