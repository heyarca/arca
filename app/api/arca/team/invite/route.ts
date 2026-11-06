import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { inviteCode, OrgError } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** Admin: the org's invite code (created on first use; `{ rotate: true }` replaces it). */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const body = (await request.json().catch(() => ({}))) as { rotate?: unknown };
  try {
    const code = await inviteCode(member.userId, member.organizationId, body.rotate === true);
    return NextResponse.json({ code, link: `${request.nextUrl.origin}/teams/join/${code}` });
  } catch (err) {
    if (err instanceof OrgError) return NextResponse.json({ error: err.message }, { status: err.status });
    throw err;
  }
}
