import { NextRequest, NextResponse } from "next/server";
import { maxUserFromRequest } from "@/lib/max/auth";
import { containsRelaySecret } from "@/lib/max/events";
import { maxStore } from "@/lib/max/store";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function POST(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  const body = (await request.json().catch(() => null)) as { caps?: unknown } | null;
  if (!body || typeof body !== "object" || Array.isArray(body)) {
    return NextResponse.json({ error: "shape" }, { status: 400 });
  }
  const caps = Array.isArray(body.caps) ? body.caps.filter((c): c is string => typeof c === "string").slice(0, 20) : [];
  if (containsRelaySecret(caps)) return NextResponse.json({ error: "secret" }, { status: 400 });
  if (!(await maxStore().heartbeat(who, caps))) {
    return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  }
  return new NextResponse(null, { status: 204 });
}

export async function GET(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  return NextResponse.json({ runners: await maxStore().runnersFor(who) });
}
