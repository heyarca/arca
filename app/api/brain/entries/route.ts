export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { and, desc, eq, ilike, isNull } from "drizzle-orm";

import { resolveOwner } from "@/lib/brain/owner";
import { db } from "@/lib/db/client";
import { memoryEntries } from "@/lib/db/schema";

const MAX_ENTRIES = 500;

// Every live entry for the owner, consolidated or not — `context` only returns
// the unconsolidated buffer. ARCA for Teams' Memory and Library list from here.
// ponytail: newest 500, no paging; add a cursor when someone has more.
export async function GET(req: Request): Promise<Response> {
  const client = db();
  if (!client) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });

  const owner = await resolveOwner(req);
  if (!owner) return Response.json({ error: "unauthorized" }, { status: 401 });

  const q = new URL(req.url).searchParams.get("q")?.trim() ?? "";
  const rows = await client
    .select({
      id: memoryEntries.id,
      text: memoryEntries.text,
      kind: memoryEntries.kind,
      source: memoryEntries.source,
      sourceRef: memoryEntries.sourceRef,
      createdAt: memoryEntries.createdAt,
    })
    .from(memoryEntries)
    .where(
      and(
        eq(memoryEntries.owner, owner),
        isNull(memoryEntries.deletedAt),
        q ? ilike(memoryEntries.text, `%${q}%`) : undefined,
      ),
    )
    .orderBy(desc(memoryEntries.createdAt))
    .limit(MAX_ENTRIES);

  return Response.json({
    entries: rows.map((e) => ({ ...e, createdAt: e.createdAt.toISOString() })),
  });
}
