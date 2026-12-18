import { after, NextRequest, NextResponse } from "next/server";
import { and, eq } from "drizzle-orm";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { isAdminOf, orgInfo } from "@/lib/commitments/org";
import { getConnection } from "@/lib/commitments/slack";
import { queueBackfill, runBackfills } from "@/lib/commitments/slack-sync";
import { db } from "@/lib/db/client";
import { slackConnections } from "@/lib/db/schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

/** "전체 가져오기": my history again, or (admin, `{ all: true }`) every connected member's. */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const body = (await request.json().catch(() => ({}))) as { all?: unknown };
  let userIds = [member.userId];
  if (body.all === true) {
    const org = await orgInfo(member.organizationId);
    if (!org || !isAdminOf(org, member.userId)) return NextResponse.json({ error: "관리자만 할 수 있어요." }, { status: 403 });
    const rows = await db()!.select({ u: slackConnections.userId }).from(slackConnections).where(and(eq(slackConnections.organizationId, member.organizationId)));
    userIds = rows.map((r) => r.u);
  } else if (!(await getConnection(member.userId))) {
    return NextResponse.json({ error: "Slack을 먼저 연결해 주세요." }, { status: 409 });
  }
  for (const id of userIds) await queueBackfill(id, member.organizationId);
  after(() => runBackfills(Date.now() + 270_000));
  return NextResponse.json({ queued: userIds.length });
}
