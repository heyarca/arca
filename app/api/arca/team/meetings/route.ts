import { NextRequest, NextResponse } from "next/server";
import { z } from "zod";

import { record } from "@/lib/arca/usage";
import { isResponse, requireMember } from "@/lib/commitments/auth";
import { createMeeting, listMeetings } from "@/lib/commitments/meetings";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 120;

const Body = z.object({
  transcript: z.string().trim().min(1).max(200_000),
  startedAt: z.string().datetime(),
  durationSec: z.number().int().min(0).max(24 * 3600).nullable().optional(),
});

export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  return NextResponse.json({ meetings: await listMeetings(member) });
}

/** A finished desktop recording: its joined transcript becomes a meeting note. */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const parsed = Body.safeParse(await request.json().catch(() => null));
  if (!parsed.success) return NextResponse.json({ error: "녹음 내용이 비어 있어요." }, { status: 400 });
  const meeting = await createMeeting(member, {
    transcript: parsed.data.transcript,
    startedAt: new Date(parsed.data.startedAt),
    durationSec: parsed.data.durationSec ?? null,
  });
  await record({ userId: member.userId, organizationId: member.organizationId, kind: "meeting_captured", ok: true });
  return NextResponse.json({ meeting });
}
