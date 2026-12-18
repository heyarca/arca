import { createHash, randomBytes } from "node:crypto";
import { createRemoteJWKSet, jwtVerify } from "jose";
import { and, eq, gt, lte, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { appleSignInChallenges, organizations, users } from "@/lib/db/schema";
import { writeDeviceClaim } from "@/lib/arca/identity";

const JWKS = createRemoteJWKSet(new URL("https://appleid.apple.com/auth/keys"));
const CHALLENGE_TTL_SECONDS = 5 * 60;
const NONCE_BYTES = 32;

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

export function isAppleNonce(value: unknown): value is string {
  return typeof value === "string" && /^[A-Za-z0-9_-]{43}$/.test(value);
}

/** Pure claim check for a payload whose Apple signature has already been verified. */
export function identityFromClaims(payload: Record<string, unknown>, nonce: string): AppleIdentity {
  if (payload.nonce !== nonce) throw new Error("Apple challenge does not match.");
  const email = typeof payload.email === "string" ? payload.email.toLowerCase().trim() : "";
  // Apple sends email_verified as a boolean or the string "true".
  const verified = payload.email_verified === true || payload.email_verified === "true";
  const sub = typeof payload.sub === "string" ? payload.sub : "";
  if (!email || !verified || !sub) throw new Error("Apple account has no verified email.");
  return { email, appleId: sub };
}

export async function verifyAppleIdentityToken(token: string, nonce: string): Promise<AppleIdentity> {
  const { payload } = await jwtVerify(token, JWKS, {
    issuer: "https://appleid.apple.com",
    audience: APPLE_AUDIENCES,
    algorithms: ["RS256"],
    requiredClaims: ["exp"],
  });
  return identityFromClaims(payload, nonce);
}

const nonceHash = (nonce: string) => createHash("sha256").update(nonce).digest("hex");
const accountFields = { userId: users.id, organizationId: users.organizationId, email: users.email };
class EmailConflict extends Error {}

export function createAppleSignInStore(database: NonNullable<ReturnType<typeof db>>) {
  return {
    async issueChallenge(deviceId: string): Promise<string> {
      const nonce = randomBytes(NONCE_BYTES).toString("base64url");
      const challenge = {
        nonceHash: nonceHash(nonce),
        expiresAt: sql`now() + make_interval(secs => ${CHALLENGE_TTL_SECONDS})`,
      };
      await database.delete(appleSignInChallenges).where(lte(appleSignInChallenges.expiresAt, sql`now()`));
      await database.insert(appleSignInChallenges).values({ deviceId, ...challenge }).onConflictDoUpdate({
        target: appleSignInChallenges.deviceId, set: challenge,
      });
      return nonce;
    },

    async linkDevice(deviceId: string, nonce: string, identity: AppleIdentity) {
      return database.transaction(async (tx) => {
        const [used] = await tx.delete(appleSignInChallenges).where(and(
          eq(appleSignInChallenges.deviceId, deviceId),
          eq(appleSignInChallenges.nonceHash, nonceHash(nonce)),
          gt(appleSignInChallenges.expiresAt, sql`clock_timestamp()`),
        )).returning({ deviceId: appleSignInChallenges.deviceId });
        if (!used) return null;

        // Match existing Google and magic-link accounts by their verified email.
        const findUser = async () => {
          const [user] = await tx.select(accountFields).from(users).where(eq(users.email, identity.email)).limit(1);
          return user;
        };
        let account = await findUser();
        if (!account) {
          try {
            account = await tx.transaction(async (savepoint) => {
              const [org] = await savepoint.insert(organizations).values({ name: identity.email })
                .returning({ id: organizations.id });
              const [user] = await savepoint.insert(users).values({ email: identity.email, organizationId: org.id })
                .onConflictDoNothing({ target: users.email }).returning(accountFields);
              // Roll back the losing organization before reading the winning account.
              if (!user) throw new EmailConflict();
              return user;
            });
          } catch (error) {
            if (!(error instanceof EmailConflict)) throw error;
            account = await findUser();
            if (!account) throw error;
          }
        }
        const claim = await writeDeviceClaim(tx, deviceId, account.userId, account.organizationId);
        return { account, claim };
      });
    },
  };
}

export function appleSignInStore() {
  const database = db();
  if (!database) throw new Error("Sign-in database is unavailable.");
  return createAppleSignInStore(database);
}
