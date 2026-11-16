/**
 * ARCA Connect account proof (docs/ARCA-PEOPLE.md §3): a short-lived ES256
 * JWT that tells the Connect relay "this request comes from ARCA account X".
 * The relay holds only the public half (`ARCA_PROOF_KEYS`), so it can check a
 * proof but never mint one. Sessions are HS256, which is why their secret is
 * not what the relay gets.
 */

import { randomUUID } from "node:crypto";

import { importJWK, SignJWT, type CryptoKey } from "jose";

export const PROOF_ISSUER = "arca";
export const PROOF_AUDIENCE = "arca-connect-relay";
export const PROOF_TTL_SECONDS = 300;

const USER_OWNER_RE = /^user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

export interface ProofKey {
  kid: string;
  key: CryptoKey;
}

export interface Proof {
  proof: string;
  expiresAt: string;
}

export type ProofSubject = { ok: true; sub: string } | { ok: false; status: 401 | 403; error: string };

/** Only signed-in or linked accounts get a proof; device and invite owners
 *  must sign in first. `sub` is the owner string exactly, uuid lowercased. */
export function proofSubject(owner: string | null): ProofSubject {
  if (!owner) return { ok: false, status: 401, error: "unauthorized" };
  const sub = owner.toLowerCase();
  if (!USER_OWNER_RE.test(sub)) return { ok: false, status: 403, error: "sign_in_required" };
  return { ok: true, sub };
}

export function subjectResponse(subject: Extract<ProofSubject, { ok: false }>): Response {
  return Response.json({ error: subject.error }, { status: subject.status });
}

export function unconfiguredResponse(): Response {
  return Response.json({ error: "connect_proof_unconfigured" }, { status: 503 });
}

/** Parses `ARCA_CONNECT_PROOF_KEY` (a private EC P-256 JWK with `kid`), or
 *  null when it is missing or not such a key. */
export async function parseProofKey(raw: string | undefined): Promise<ProofKey | null> {
  if (!raw?.trim()) return null;
  let jwk: unknown;
  try {
    jwk = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof jwk !== "object" || jwk === null) return null;
  const { kty, crv, x, y, d, kid } = jwk as Record<string, unknown>;
  if (kty !== "EC" || crv !== "P-256") return null;
  if (typeof x !== "string" || typeof y !== "string" || typeof d !== "string") return null;
  if (typeof kid !== "string" || !kid) return null;
  try {
    const key = await importJWK({ kty, crv, x, y, d }, "ES256", { extractable: false });
    return key instanceof Uint8Array ? null : { kid, key };
  } catch {
    return null;
  }
}

let cached: { raw: string | undefined; key: Promise<ProofKey | null> } | null = null;

/** The configured signing key, parsed once per value of the variable. */
export function proofKey(): Promise<ProofKey | null> {
  const raw = process.env.ARCA_CONNECT_PROOF_KEY;
  if (!cached || cached.raw !== raw) cached = { raw, key: parseProofKey(raw) };
  return cached.key;
}

export async function signProof(signing: ProofKey, sub: string, nowMs = Date.now()): Promise<Proof> {
  const iat = Math.floor(nowMs / 1000);
  const exp = iat + PROOF_TTL_SECONDS;
  const proof = await new SignJWT({})
    .setProtectedHeader({ alg: "ES256", typ: "JWT", kid: signing.kid })
    .setIssuer(PROOF_ISSUER)
    .setAudience(PROOF_AUDIENCE)
    .setSubject(sub)
    .setIssuedAt(iat)
    .setExpirationTime(exp)
    .setJti(randomUUID())
    .sign(signing.key);
  return { proof, expiresAt: new Date(exp * 1000).toISOString() };
}
