import { NextRequest, NextResponse } from "next/server";
import { maxUserFromRequest } from "@/lib/max/auth";
import { validateEvent } from "@/lib/max/events";
import { appendEvent, eventsAfter } from "@/lib/max/store";
import { longPoll } from "@/lib/max/longpoll";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 30;

export async function POST(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  const v = validateEvent(await request.json().catch(() => null));
  if (!v.ok) return NextResponse.json({ error: v.error }, { status: 400 });
  const event = await appendEvent(who.userId, v.value);
  return NextResponse.json({ event }, { status: 201 });
}

export async function GET(request: NextRequest) {
  const who = await maxUserFromRequest(request);
  if (!who) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
  const after = Math.max(0, Number(request.nextUrl.searchParams.get("after") ?? 0) || 0);
  const wait = Math.min(25, Math.max(0, Number(request.nextUrl.searchParams.get("wait") ?? 0) || 0));
  const events = await longPoll(() => eventsAfter(who.userId, after), { waitMs: wait * 1000, stepMs: 300 });
  return NextResponse.json({ events });
}
