import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { getConnection, mentionsFor } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** Stored Slack messages from the last two weeks that are for me — candidates for 할 일. */
export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const conn = await getConnection(member.userId);
  if (!conn || conn.organizationId !== member.organizationId) return NextResponse.json({ error: "Slack을 먼저 연결해 주세요." }, { status: 409 });
  try {
    return NextResponse.json({ items: await mentionsFor(member, conn) });
  } catch (err) {
    return NextResponse.json({ error: err instanceof Error ? err.message : "Slack 검색 실패" }, { status: 502 });
  }
}
