import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { listBoard } from "@/lib/commitments/board";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** ARCA for Teams: the organization's members and its shared board. */
export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const board = await listBoard(member);
  return NextResponse.json({ organizationId: member.organizationId, me: member.userId, ...board });
}
