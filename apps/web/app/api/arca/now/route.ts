import { NextRequest, NextResponse } from "next/server";

import { isPushAuthorized, loadNow, nowOwner, nowPushSchema, readAccess, saveNow } from "@/lib/arca/now";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

const noStore = { "Cache-Control": "no-store" };

/**
 * GET  — the owner's current "Now" card (ARCA widget, Shortcuts).
 *        Requires a device token linked to the single configured owner.
 * POST — the Mac mini ranker replaces the card (and optionally the wallpaper
 *        PNG). Push secret only.
 */
export async function GET(request: NextRequest) {
  const owner = nowOwner();
  if (!owner) return NextResponse.json({ error: "Not available for this account." }, { status: 403, headers: noStore });
  const access = await readAccess(request, owner);
  if (access === "unauthorized") {
    return NextResponse.json({ error: "Not signed in." }, { status: 401, headers: noStore });
  }
  if (access === "forbidden") {
    return NextResponse.json({ error: "Not available for this account." }, { status: 403, headers: noStore });
  }
  try {
    const row = await loadNow(owner);
    if (!row) return NextResponse.json({ error: "No card yet." }, { status: 404, headers: noStore });
    return NextResponse.json(
      {
        ...row.card,
        received_at: new Date(row.updated_at).toISOString(),
        has_wallpaper: Boolean(row.png_updated_at),
      },
      { headers: noStore },
    );
  } catch (err) {
    console.error("arca.now.read_failed", err instanceof Error ? err.message : err);
    return NextResponse.json({ error: "Storage unavailable." }, { status: 503, headers: noStore });
  }
}

export async function POST(request: NextRequest) {
  if (!isPushAuthorized(request)) {
    return NextResponse.json({ error: "Not signed in." }, { status: 401, headers: noStore });
  }
  const owner = nowOwner();
  if (!owner) return NextResponse.json({ error: "No mailbox configured." }, { status: 503, headers: noStore });
  let parsed;
  try {
    parsed = nowPushSchema.safeParse(await request.json());
  } catch {
    return NextResponse.json({ error: "Body must be JSON." }, { status: 400, headers: noStore });
  }
  if (!parsed.success) {
    return NextResponse.json({ error: "Invalid card.", issues: parsed.error.issues.slice(0, 5) }, { status: 400, headers: noStore });
  }
  const { card, png_b64, png_type } = parsed.data;
  const png = png_b64 ? Buffer.from(png_b64, "base64") : undefined;
  try {
    await saveNow(owner, card, png, png_type);
  } catch (err) {
    console.error("arca.now.write_failed", err instanceof Error ? err.message : err);
    return NextResponse.json({ error: "Storage unavailable." }, { status: 503, headers: noStore });
  }
  return NextResponse.json({ ok: true, png_bytes: png?.length ?? 0 }, { headers: noStore });
}
