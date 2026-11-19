import { timingSafeEqual } from "node:crypto";

import { sql } from "drizzle-orm";
import { z } from "zod";

import { deviceIdFromRequest } from "@/lib/arca/device";
import { deviceAccount } from "@/lib/arca/identity";
import { db } from "@/lib/db/client";

/**
 * "Now" card: the single most important thing for the owner right now.
 *
 * The ranking happens on the owner's Mac mini (it can read the plan, calendar
 * and local streams this server never sees); it pushes the finished card here
 * with a server secret. The ARCA widget reads it back with the device token the
 * app already holds, and the iOS Shortcuts wallpaper reads the rendered PNG
 * with a long random key. One row per owner — this is a mailbox, not a log.
 */

export const nowCardSchema = z.object({
  title: z.string().min(1).max(80),
  subtitle: z.string().max(160).default(""),
  kind: z.enum(["flight", "deadline", "approval", "reply", "plan", "calm"]),
  due_at: z.string().datetime({ offset: true }).nullable().default(null),
  deeplink: z.string().max(300).nullable().default(null),
  updated_at: z.string().datetime({ offset: true }),
  next: z
    .array(
      z.object({
        title: z.string().min(1).max(80),
        subtitle: z.string().max(160).default(""),
        kind: z.enum(["flight", "deadline", "approval", "reply", "plan", "calm"]),
        due_at: z.string().datetime({ offset: true }).nullable().default(null),
      }),
    )
    .max(2)
    .default([]),
});

export type NowCard = z.infer<typeof nowCardSchema>;

export const nowPushSchema = z.object({
  card: nowCardSchema,
  png_b64: z.string().max(6_000_000).optional(),
  png_type: z.enum(["image/png", "image/jpeg"]).optional(),
});

/** One explicitly configured account owns this mailbox. Never pick the first of several. */
export function nowOwner(): string | null {
  const owner = process.env.ARCA_NOW_OWNERS?.trim().toLowerCase();
  return owner && z.string().email().safeParse(owner).success ? owner : null;
}

function safeEqual(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  const x = Buffer.from(a);
  const y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x, y);
}

function bearer(request: Request): string | null {
  const h = request.headers.get("authorization");
  return h?.toLowerCase().startsWith("bearer ") ? h.slice(7).trim() : null;
}

function separateKeys(): boolean {
  return !safeEqual(process.env.ARCA_NOW_SECRET?.trim(), process.env.ARCA_NOW_WALLPAPER_KEY?.trim());
}

export function isPushAuthorized(request: Request): boolean {
  return separateKeys() && safeEqual(bearer(request), process.env.ARCA_NOW_SECRET?.trim());
}

export function isWallpaperKey(key: string | null): boolean {
  return separateKeys() && safeEqual(key, process.env.ARCA_NOW_WALLPAPER_KEY?.trim());
}

/** The structured card is private to the configured owner's linked devices. */
export async function readAccess(request: Request, owner: string): Promise<"ok" | "forbidden" | "unauthorized"> {
  const deviceId = deviceIdFromRequest(request);
  if (!deviceId) return "unauthorized";
  const account = await deviceAccount(deviceId);
  return account?.email.toLowerCase() === owner ? "ok" : "forbidden";
}

let ready: Promise<void> | null = null;

/** Additive, idempotent: one new table, nothing else touched. */
function ensureNowSchema(): Promise<void> {
  const database = db();
  if (!database) return Promise.reject(new Error("DATABASE_URL is not set"));
  ready ??= database
    .execute(
      sql`CREATE TABLE IF NOT EXISTS "arca_now" (
        "owner" text PRIMARY KEY NOT NULL,
        "card" jsonb NOT NULL,
        "png" bytea,
        "png_type" text,
        "png_updated_at" timestamp with time zone,
        "updated_at" timestamp with time zone DEFAULT now() NOT NULL
      )`,
    )
    .then(() => undefined)
    .catch((err) => {
      ready = null;
      throw err;
    });
  return ready;
}

export async function saveNow(owner: string, card: NowCard, png?: Buffer, pngType?: string) {
  await ensureNowSchema();
  const database = db()!;
  const cardJson = JSON.stringify(card);
  if (png) {
    await database.execute(sql`
      INSERT INTO "arca_now" ("owner", "card", "png", "png_type", "png_updated_at", "updated_at")
      VALUES (${owner}, ${cardJson}::jsonb, ${png}, ${pngType ?? "image/png"}, now(), now())
      ON CONFLICT ("owner") DO UPDATE SET "card" = EXCLUDED."card", "png" = EXCLUDED."png",
        "png_type" = EXCLUDED."png_type", "png_updated_at" = now(), "updated_at" = now()`);
  } else {
    await database.execute(sql`
      INSERT INTO "arca_now" ("owner", "card", "updated_at")
      VALUES (${owner}, ${cardJson}::jsonb, now())
      ON CONFLICT ("owner") DO UPDATE SET "card" = EXCLUDED."card", "updated_at" = now()`);
  }
}

type Row = {
  card: NowCard;
  png: Buffer | null;
  png_type: string | null;
  updated_at: string | Date;
  png_updated_at: string | Date | null;
};

export async function loadNow(owner: string, withPng = false): Promise<Row | null> {
  await ensureNowSchema();
  const database = db()!;
  const rows = (withPng
    ? await database.execute(sql`SELECT "card", "png", "png_type", "updated_at", "png_updated_at" FROM "arca_now" WHERE "owner" = ${owner}`)
    : await database.execute(sql`SELECT "card", NULL::bytea AS "png", "png_type", "updated_at", "png_updated_at" FROM "arca_now" WHERE "owner" = ${owner}`)) as unknown as Row[];
  return rows[0] ?? null;
}
