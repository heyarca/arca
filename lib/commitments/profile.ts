import { eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { profiles, type ProfileSource } from "@/lib/db/schema";
import { mergeGoogleIntoProfile } from "./profile-merge";
import { ensureCommitmentSchema } from "./schema-bootstrap";

export const AVATAR_DATA_MAX = 150_000;

export type ProfileRow = typeof profiles.$inferSelect;

export async function getProfile(userId: string): Promise<ProfileRow | null> {
  const database = db();
  if (!database) return null;
  await ensureCommitmentSchema();
  const [row] = await database.select().from(profiles).where(eq(profiles.userId, userId)).limit(1);
  return row ?? null;
}

export async function hasConfirmedProfile(userId: string): Promise<boolean> {
  const p = await getProfile(userId);
  return Boolean(p?.confirmedAt);
}

/** Writes ONLY what the user confirmed. Replaces the row wholesale so a
 *  correction never leaves stale inferred fields behind. */
export async function confirmProfile(
  userId: string,
  input: { displayName: string | null; headline: string | null; role?: string | null; company: string | null; companyUrl: string | null; avatarUrl: string | null; sources: ProfileSource[] },
): Promise<ProfileRow> {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  const values = {
    userId,
    displayName: input.displayName?.slice(0, 120) || null,
    headline: input.headline?.slice(0, 200) || null,
    // Omitted (web onboarding) leaves the stored role alone; null clears it.
    role: input.role === undefined ? undefined : input.role?.slice(0, 120) || null,
    company: input.company?.slice(0, 120) || null,
    companyUrl: input.companyUrl?.slice(0, 300) || null,
    // A picked photo arrives as a small data: URL (desktop resizes to 256px).
    avatarUrl: input.avatarUrl?.slice(0, input.avatarUrl.startsWith("data:image/") ? AVATAR_DATA_MAX : 500) || null,
    sources: input.sources.slice(0, 10),
    confirmedAt: new Date(),
    updatedAt: new Date(),
  };
  const [row] = await database
    .insert(profiles)
    .values(values)
    .onConflictDoUpdate({ target: profiles.userId, set: values })
    .returning();
  return row;
}

export async function deleteProfile(userId: string): Promise<void> {
  const database = db();
  if (!database) return;
  await ensureCommitmentSchema();
  await database.delete(profiles).where(eq(profiles.userId, userId));
}

/** Google sign-in: fill only the empty name/photo cells (see profile-merge.ts).
 *  Never sets `confirmedAt` — the user still confirms in the app. */
export async function seedProfileFromGoogle(
  userId: string,
  google: { name?: string; picture?: string },
): Promise<void> {
  const database = db();
  if (!database) return;
  const existing = await getProfile(userId);
  const next = mergeGoogleIntoProfile(existing, google);
  if (!next) return;
  await database
    .insert(profiles)
    .values({ userId, ...next })
    .onConflictDoUpdate({ target: profiles.userId, set: { ...next, updatedAt: new Date() } });
}
