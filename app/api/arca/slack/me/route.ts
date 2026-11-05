import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { deleteConnection, getConnection, getSlackApp } from "@/lib/commitments/slack";
import { progress } from "@/lib/commitments/slack-sync";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const [app, conn] = await Promise.all([getSlackApp(member.organizationId), getConnection(member.userId)]);
  const connected = Boolean(conn && conn.organizationId === member.organizationId);
  return NextResponse.json({
    appConfigured: Boolean(app),
    connected,
    teamName: connected ? conn!.teamName : null,
    backfill: connected ? await progress(member.organizationId, member.userId) : null,
  });
}

export async function DELETE(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  await deleteConnection(member.userId);
  return NextResponse.json({ ok: true });
}
