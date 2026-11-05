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
    console.error("arca.slack.mentions_failed", err instanceof Error ? err.message.slice(0, 500) : err);
    return NextResponse.json({ error: "Slack 메시지를 불러오지 못했어요. 잠시 후 다시 시도해 주세요." }, { status: 502 });
  }
}
