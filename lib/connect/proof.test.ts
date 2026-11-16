// npm run test:connect — account proof (docs/ARCA-PEOPLE.md §3). No network.

import assert from "node:assert/strict";
import { webcrypto } from "node:crypto";
import { describe, it } from "node:test";

import { decodeProtectedHeader, exportJWK, generateKeyPair, importJWK, jwtVerify, type JWK } from "jose";

import { parseProofKey, PROOF_AUDIENCE, PROOF_ISSUER, PROOF_TTL_SECONDS, proofKey, proofSubject, signProof } from "./proof.ts";

const USER = "user:0f8fad5b-d9cb-469f-a165-70867728950e";

async function testKeyPair(kid = "test-kid") {
  const { publicKey, privateKey } = await generateKeyPair("ES256", { extractable: true });
  const priv = { ...(await exportJWK(privateKey)), kid };
  const pub = { ...(await exportJWK(publicKey)), kid };
  return { privJson: JSON.stringify(priv), priv, pub };
}

function b64url(s: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(Buffer.from(s, "base64url"));
}

describe("proofSubject", () => {
  const ID = USER.slice(5);
  const accounts = (emails: Record<string, string>) => async (id: string) => emails[id] ?? null;
  const real = accounts({ [ID]: "me@thezonebio.com" });

  it("401 without an owner, without looking anything up", async () => {
    let looked = false;
    const spy = async () => ((looked = true), "me@thezonebio.com");
    assert.deepEqual(await proofSubject(null, spy), { ok: false, status: 401, error: "unauthorized" });
    assert.equal(looked, false);
  });
  it("403 sign_in_required for device and invite owners and malformed user owners", async () => {
    for (const owner of ["device:abc", "email:me@x.com", "user:not-a-uuid", `USER:${ID}`, `${USER}\n`, `user: ${ID}`]) {
      assert.deepEqual(await proofSubject(owner, real), { ok: false, status: 403, error: "sign_in_required" }, owner);
    }
  });
  it("403 sign_in_required for a synthetic device user (free-tier e-mail)", async () => {
    for (const email of [`dev-abc@arca.device`, `DEV-ABC@ARCA.DEVICE`]) {
      assert.deepEqual(await proofSubject(USER, accounts({ [ID]: email })), { ok: false, status: 403, error: "sign_in_required" });
    }
  });
  it("403 sign_in_required when the account does not exist", async () => {
    assert.deepEqual(await proofSubject(USER, accounts({})), { ok: false, status: 403, error: "sign_in_required" });
  });
  it("503 unavailable when the account cannot be checked", async () => {
    const down = async () => {
      throw new Error("no database");
    };
    assert.deepEqual(await proofSubject(USER, down), { ok: false, status: 503, error: "unavailable" });
  });
  it("accepts a real account, looked up by its lowercase id", async () => {
    const seen: string[] = [];
    const lookup = async (id: string) => (seen.push(id), "me@thezonebio.com");
    assert.deepEqual(await proofSubject(USER, lookup), { ok: true, sub: USER });
    assert.deepEqual(await proofSubject(`user:${ID.toUpperCase()}`, lookup), { ok: true, sub: USER });
    assert.deepEqual(seen, [ID, ID]);
  });
});

describe("parseProofKey", () => {
  it("rejects missing and invalid configuration", async () => {
    const { priv, pub } = await testKeyPair();
    const p256Public = JSON.stringify(pub);
    const noKid = JSON.stringify({ ...priv, kid: undefined });
    const { privateKey: p384 } = await generateKeyPair("ES384", { extractable: true });
    const wrongCurve = JSON.stringify({ ...(await exportJWK(p384)), kid: "k" });
    const badD = JSON.stringify({ ...priv, d: "AAAA" });
    const mismatched = JSON.stringify({ ...priv, d: (await testKeyPair()).priv.d });
    for (const raw of [undefined, "", "  ", "not json", "[]", "null", p256Public, noKid, wrongCurve, badD, mismatched]) {
      assert.equal(await parseProofKey(raw), null, String(raw).slice(0, 20));
    }
  });
  it("parses a private P-256 JWK into a non-extractable key", async () => {
    const { privJson } = await testKeyPair("k1");
    const parsed = await parseProofKey(privJson);
    assert.ok(parsed);
    assert.equal(parsed.kid, "k1");
    assert.equal(parsed.key.extractable, false);
  });
  it("proofKey parses the environment once per value", async () => {
    const prev = process.env.ARCA_CONNECT_PROOF_KEY;
    try {
      delete process.env.ARCA_CONNECT_PROOF_KEY;
      assert.equal(await proofKey(), null);
      const { privJson } = await testKeyPair("env-kid");
      process.env.ARCA_CONNECT_PROOF_KEY = privJson;
      const first = await proofKey();
      assert.equal(first?.kid, "env-kid");
      assert.equal(await proofKey(), first);
    } finally {
      if (prev === undefined) delete process.env.ARCA_CONNECT_PROOF_KEY;
      else process.env.ARCA_CONNECT_PROOF_KEY = prev;
    }
  });
});

describe("signProof", () => {
  it("has the contract header, claims and five-minute life", async () => {
    const { privJson, pub } = await testKeyPair("kid-1");
    const key = (await parseProofKey(privJson))!;
    const now = Date.UTC(2026, 10, 16, 8, 0, 0);
    const { proof, expiresAt } = await signProof(key, USER, now);

    assert.deepEqual(decodeProtectedHeader(proof), { alg: "ES256", typ: "JWT", kid: "kid-1" });
    const { payload } = await jwtVerify(proof, await importJWK(pub as JWK, "ES256"), {
      issuer: PROOF_ISSUER,
      audience: PROOF_AUDIENCE,
      currentDate: new Date(now),
    });
    assert.deepEqual(Object.keys(payload).sort(), ["aud", "exp", "iat", "iss", "jti", "sub"]);
    assert.equal(payload.iss, "arca");
    assert.equal(payload.aud, "arca-connect-relay");
    assert.equal(payload.sub, USER);
    assert.equal(payload.iat, now / 1000);
    assert.equal(payload.exp, now / 1000 + PROOF_TTL_SECONDS);
    assert.equal(PROOF_TTL_SECONDS, 300);
    assert.equal(expiresAt, new Date(now + 300_000).toISOString());
    assert.match(String(payload.jti), /^[0-9a-f-]{36}$/);
  });

  it("uses a fresh jti for every proof", async () => {
    const key = (await parseProofKey((await testKeyPair()).privJson))!;
    const jti = async () => JSON.parse(Buffer.from((await signProof(key, USER)).proof.split(".")[1], "base64url").toString()).jti;
    assert.notEqual(await jti(), await jti());
  });

  it("verifies with plain WebCrypto ECDSA over the raw r||s signature", async () => {
    const { privJson, pub } = await testKeyPair();
    const { proof } = await signProof((await parseProofKey(privJson))!, USER);
    const [h, p, s] = proof.split(".");
    const sig = b64url(s);
    assert.equal(sig.length, 64, "JOSE ES256 signature is 64 raw bytes, not DER");
    const key = await webcrypto.subtle.importKey(
      "jwk",
      { kty: "EC", crv: "P-256", x: pub.x, y: pub.y },
      { name: "ECDSA", namedCurve: "P-256" },
      false,
      ["verify"],
    );
    const data = new TextEncoder().encode(`${h}.${p}`);
    assert.equal(await webcrypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, sig, data), true);
    const tampered = new TextEncoder().encode(`${h}.${p}x`);
    assert.equal(await webcrypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, sig, tampered), false);
  });

  it("does not verify under another key", async () => {
    const a = await testKeyPair();
    const b = await testKeyPair();
    const { proof } = await signProof((await parseProofKey(a.privJson))!, USER);
    await assert.rejects(jwtVerify(proof, await importJWK(b.pub as JWK, "ES256")));
  });
});
