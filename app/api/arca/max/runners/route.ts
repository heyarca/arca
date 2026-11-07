import { NextRequest, NextResponse } from "next/server";
import { maxUserFromRequest } from "@/lib/max/auth";
import { heartbeat, runnersFor } from "@/lib/max/store";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function POST(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  const body = (await request.json().catch(() => ({}))) as { caps?: unknown };
  const caps = Array.isArray(body.caps) ? body.caps.filter((c): c is string => typeof c === "string").slice(0, 20) : [];
  await heartbeat(who.userId, who.deviceId, caps);
  return new NextResponse(null, { status: 204 });
}

export async function GET(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  return NextResponse.json({ runners: await runnersFor(who.userId) });
}
