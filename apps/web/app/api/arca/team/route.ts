import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { listBoard } from "@/lib/commitments/board";
import { isAdminOf, orgInfo } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** ARCA for Teams: the organization's members and its shared board. */
export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const [board, org] = await Promise.all([listBoard(member), orgInfo(member.organizationId)]);
  const admin = org ? isAdminOf(org, member.userId) : false;
  return NextResponse.json({
    organizationId: member.organizationId,
    me: member.userId,
    org: org && {
      id: org.id,
      name: org.name,
      plan: org.plan,
      adminUserId: org.adminUserId ?? (admin ? member.userId : null),
      isAdmin: admin,
      // Only the admin sees (and shares) the invite code.
      joinCode: admin ? org.joinCode : null,
    },
    ...board,
  });
}
