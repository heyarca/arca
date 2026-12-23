import { randomBytes, randomUUID } from "node:crypto";
import { and, count, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { isFreeTier } from "@/lib/cloud";
import { memoryKeys, memoryReads, memoryRecords, users } from "@/lib/db/schema";
import { openKey, reject, route } from "@/lib/memory/http";
import { eraseLegacy } from "@/lib/memory/legacy";
import { seal } from "@/lib/memory/seal";

export const maxDuration = 300;

export const GET = route(z.strictObject({}), async ({ tx, owner, device, key }) => {
  if (!key) return Response.json({ on: false, writer: null, records: 0, updatedAt: null });
  const [{ records }] = await tx.select({ records: count() }).from(memoryRecords)
    .where(and(eq(memoryRecords.owner, owner), isNull(memoryRecords.deletedAt)));
  return Response.json({
    on: true, writer: key.writer === device ? "this" : "other", epoch: key.epoch, records, updatedAt: key.updatedAt,
  });
});

export const PUT = route(z.strictObject({ takeover: z.boolean().optional() }), async (ctx, { takeover }) => {
  const { tx, owner, device, key, master } = ctx;
  if (!device) reject(403, "deviceRequired");
  const [{ email }] = await tx.select({ email: users.email }).from(users).where(eq(users.id, owner.slice(5)));
  // An account made for one device, without a sign-in, has no second device to read this. Anyone can make many.
  if (isFreeTier(email)) reject(403, "accountRequired");
  if (key?.writer === device) {
    openKey(ctx);
    return Response.json({ epoch: key.epoch });
  }
  if (key && !takeover) reject(409, "otherMac");
  if (key) await tx.delete(memoryKeys).where(eq(memoryKeys.owner, owner));
  const epoch = randomUUID();
  const wrappedKey = seal(master, [owner, epoch], randomBytes(32).toString("base64"));
  await tx.insert(memoryKeys).values({ owner, epoch, writer: device, wrappedKey });
  return Response.json({ epoch });
});

export const DELETE = route(z.strictObject({ confirm: z.enum(["copy", "delete"]) }), async ({ tx, owner }, { confirm }) => {
  await tx.delete(memoryKeys).where(eq(memoryKeys.owner, owner));
  // Turning a Mac's copy off must not take what the phone saved here on its own.
  if (confirm === "copy") return Response.json({ on: false });
  await tx.delete(memoryReads).where(eq(memoryReads.owner, owner));
  await eraseLegacy(tx, owner);
  return Response.json({ on: false });
});
