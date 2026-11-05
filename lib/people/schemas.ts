// Request schemas for /api/brain/people/*. Bounds mirror arca-connect's
// Shared/Model.swift limits where one exists, so anything the connect app can
// send is accepted and nothing much larger is.

import { z } from "zod";

const str = (max: number) => z.string().trim().max(max);
const optStr = (max: number) => str(max).nullish();

/** Same grammar as lib/people/logic.ts normalizeHandle (and arca-connect's
 *  Profile.validHandle), case-folded: a handle the matcher would discard is
 *  rejected here instead of silently creating an unmatched duplicate. */
const handleSchema = z
  .string()
  .trim()
  .transform((v) => v.toLowerCase())
  .pipe(z.string().regex(/^[a-z0-9][a-z0-9_-]{0,31}$/, "invalid handle"));

/** Relay owner ids are server-minted UUIDs (lib/people/logic.ts
 *  normalizeArcaOwner). Anything else would pass here, be dropped by the
 *  matcher, and let the same person be created again on every submission. */
const relayOwnerSchema = z
  .string()
  .trim()
  .transform((v) => v.toLowerCase())
  .pipe(z.string().regex(/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/, "invalid relay owner id"));

/** RFC 3339 with an offset, and a real calendar date: `new Date()` would
 *  turn 2026-02-31 into March 3 without complaint. */
export const isoDateTime = z.iso.datetime({ offset: true });

export const socialsSchema = z.record(z.string().max(40), z.string().max(300)).refine((o) => Object.keys(o).length <= 30, "too many socials");

export const personInputSchema = z.object({
  name: str(120).min(1),
  arcaOwner: relayOwnerSchema.nullish(),
  handle: handleSchema.nullish(),
  company: optStr(120),
  role: optStr(120),
  bio: optStr(500),
  emails: z.array(str(254)).max(10).optional(),
  phones: z.array(str(40)).max(10).optional(),
  links: z.array(str(300)).max(10).optional(),
  socials: socialsSchema.nullish(),
  photoUrl: optStr(500),
  avatar: z.number().int().min(0).max(64).nullish(),
});

export const encounterInputSchema = z.object({
  at: isoDateTime,
  place: optStr(200),
  placeLabel: optStr(200),
  lat: z.number().min(-90).max(90).nullish(),
  lng: z.number().min(-180).max(180).nullish(),
  via: z.enum(["ring", "card", "qr", "link", "meeting", "chat", "manual"]),
  source: z.enum(["connect", "meeting", "chat", "manual"]),
  sourceRef: optStr(200),
  recordingConsent: z.boolean().nullish(),
  note: optStr(1000),
});

/** POST /api/brain/people — create-or-match, optionally with the encounter
 *  that produced it, in one transaction. */
export const upsertBodySchema = personInputSchema.extend({
  encounter: encounterInputSchema.optional(),
});

export const patchBodySchema = z.object({
  name: str(120).min(1).optional(),
  company: optStr(120),
  role: optStr(120),
  bio: optStr(500),
  emails: z.array(str(254)).max(10).optional(),
  phones: z.array(str(40)).max(10).optional(),
  links: z.array(str(300)).max(10).optional(),
  socials: socialsSchema.nullish(),
  photoUrl: optStr(500),
  avatar: z.number().int().min(0).max(64).nullish(),
});

export const mergeBodySchema = z.object({
  winner: z.string().uuid(),
  loser: z.string().uuid(),
});

export const bindPageBodySchema = z.object({
  slug: str(80).min(1),
});

export const connectHandleBodySchema = z.object({
  handle: handleSchema,
  relayOwnerId: relayOwnerSchema,
});

/** One person reference on a remember entry or a commitment. */
export const personRefSchema = z
  .object({
    id: z.string().uuid().optional(),
    handle: handleSchema.optional(),
    arcaOwner: relayOwnerSchema.optional(),
    email: str(254).optional(),
    phone: str(40).optional(),
  })
  .refine((r) => Boolean(r.id || r.handle || r.arcaOwner || r.email || r.phone), "empty person reference");
