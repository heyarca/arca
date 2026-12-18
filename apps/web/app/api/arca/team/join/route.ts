import { NextRequest, NextResponse } from "next/server";

import { issueSession, sessionFromRequest, setSessionCookie } from "@/lib/arca/session";
import { isResponse, requireMember } from "@/lib/commitments/auth";
import { joinByCode, OrgError } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** A signed-in person enters an invite code: they (and their devices) move into that org. */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const body = (await request.json().catch(() => ({}))) as { code?: unknown };
  if (typeof body.code !== "string") return NextResponse.json({ error: "초대 코드를 입력해 주세요." }, { status: 400 });
  try {
    const org = await joinByCode(member.userId, body.code);
    const res = NextResponse.json({ org: { id: org.id, name: org.name } });
    // A web session carries its org in the claims: reissue so everything agrees.
    const session = await sessionFromRequest(request);
    if (session) setSessionCookie(res, await issueSession({ ...session, organizationId: org.id }));
    return res;
  } catch (err) {
    if (err instanceof OrgError) return NextResponse.json({ error: err.message }, { status: err.status });
    throw err;
  }
}
