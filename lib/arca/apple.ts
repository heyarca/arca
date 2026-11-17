/**
 * Sign in with Apple — the native sheet on iPhone/Mac hands the app an
 * identity token; the app posts it here. Same accounts as Google and the
 * magic link: verified email is the join key, and a first sign-in creates
 * a user + organization.
 *
 * Apple sends the real email or a private-relay address. Either is verified
 * by Apple, so either works as the account email.
 */

import { createRemoteJWKSet, jwtVerify } from "jose";
import { eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { organizations, users } from "@/lib/db/schema";

const JWKS = createRemoteJWKSet(new URL("https://appleid.apple.com/auth/keys"));

/** The apps that may present an Apple identity token (token `aud`). */
export const APPLE_AUDIENCES = [
  "com.thezone.arca.voice",
  "com.thezone.arca.beta",
  "com.thezone.arca.voice.test",
];

export interface AppleIdentity {
  email: string;
  appleId: string;
}

/** Pure claim check, split out so it can be tested without network. */
export function identityFromClaims(payload: Record<string, unknown>): AppleIdentity {
  const email = typeof payload.email === "string" ? payload.email.toLowerCase().trim() : "";
  // Apple sends email_verified as a boolean or the string "true".
  const verified = payload.email_verified === true || payload.email_verified === "true";
  const sub = typeof payload.sub === "string" ? payload.sub : "";
  if (!email || !verified || !sub) throw new Error("Apple account has no verified email.");
  return { email, appleId: sub };
}

export async function verifyAppleIdentityToken(token: string): Promise<AppleIdentity> {
  const { payload } = await jwtVerify(token, JWKS, {
    issuer: "https://appleid.apple.com",
    audience: APPLE_AUDIENCES,
  });
  return identityFromClaims(payload as Record<string, unknown>);
}

export async function linkOrCreateAppleUser(identity: AppleIdentity) {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set — sign-in is unavailable.");
  const [existing] = await database.select().from(users).where(eq(users.email, identity.email)).limit(1);
  if (existing) {
    return { userId: existing.id, organizationId: existing.organizationId, email: existing.email };
  }
  const [org] = await database.insert(organizations).values({ name: identity.email }).returning();
  const [user] = await database
    .insert(users)
    .values({ email: identity.email, organizationId: org.id })
    .returning();
  return { userId: user.id, organizationId: org.id, email: user.email };
}
