import { NextRequest, NextResponse } from "next/server";

import { isWallpaperKey, loadNow, nowOwner } from "@/lib/arca/now";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/**
 * The rendered lock-screen wallpaper for iOS Shortcuts ("Get Contents of URL"
 * → "Set Wallpaper"). Shortcuts can't hold a device token, so this one takes a
 * long random key in `?k=`.
 */
export async function GET(request: NextRequest) {
  const key = request.nextUrl.searchParams.get("k");
  if (!isWallpaperKey(key)) {
    return NextResponse.json({ error: "Not signed in." }, { status: 401, headers: { "Cache-Control": "no-store" } });
  }
  const owner = nowOwner();
  if (!owner) return NextResponse.json({ error: "Not available." }, { status: 403, headers: { "Cache-Control": "no-store" } });
  try {
    const row = await loadNow(owner, true);
    if (!row?.png) {
      return NextResponse.json({ error: "No wallpaper yet." }, { status: 404, headers: { "Cache-Control": "no-store" } });
    }
    return new NextResponse(new Uint8Array(row.png), {
      headers: {
        "Content-Type": row.png_type ?? "image/png",
        "Cache-Control": "no-store",
        "Content-Disposition": 'inline; filename="arca-now.png"',
      },
    });
  } catch (err) {
    console.error("arca.now.png_failed", err instanceof Error ? err.message : err);
    return NextResponse.json({ error: "Storage unavailable." }, { status: 503, headers: { "Cache-Control": "no-store" } });
  }
}
