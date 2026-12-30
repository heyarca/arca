import { and, desc, eq, gte } from "drizzle-orm";
import { z } from "zod";
import { memoryReads } from "@/lib/db/schema";
import { cutoff, route } from "@/lib/memory/http";

export const GET = route(z.strictObject({}), async ({ tx, owner }) => {
  const { at, who, why, count } = memoryReads;
  const reads = await tx.select({ at, who, why, count }).from(memoryReads)
    .where(and(eq(memoryReads.owner, owner), gte(at, cutoff))).orderBy(desc(at));
  return Response.json({ reads });
});
