import { timingSafeEqual } from "node:crypto";
import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { isAdminOf, orgInfo } from "@/lib/commitments/org";
import { createRegistrationLink } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

function isOperator(request: NextRequest) {
  const want = process.env.ARCA_ADMIN_TOKEN?.trim();
  const got = request.headers.get("authorization")?.replace(/^Bearer\s+/i, "").trim() ?? "";
  return Boolean(want) && got.length === want!.length && timingSafeEqual(Buffer.from(got), Buffer.from(want!));
}

/** A one-time (24h) link where someone pastes Slack app credentials.
 *  Team admin → their org's in-house app. Operator (ARCA_ADMIN_TOKEN) + `{ kind: "distributed" }` → our app. */
export async function POST(request: NextRequest) {
  const body = (await request.json().catch(() => ({}))) as { kind?: unknown };
  if (body.kind === "distributed") {
    if (!isOperator(request)) return NextResponse.json({ error: "unauthorized" }, { status: 401 });
    return NextResponse.json({ url: await createRegistrationLink(request.nextUrl.origin, "distributed", null, null), expiresInHours: 24 });
  }
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const org = await orgInfo(member.organizationId);
  if (!org || !isAdminOf(org, member.userId)) return NextResponse.json({ error: "관리자만 만들 수 있어요." }, { status: 403 });
  return NextResponse.json({ url: await createRegistrationLink(request.nextUrl.origin, "org", member.organizationId, member.userId), expiresInHours: 24 });
}
