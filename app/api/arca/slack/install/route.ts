import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { isAdminOf, orgInfo } from "@/lib/commitments/org";
import { getGlobalApp, getSlackApp, signState, SLACK_BOT_SCOPES, SLACK_USER_SCOPES, slackRedirectUri } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** "Add to Slack" with our distributed app, for a team that has no in-house app. Admin only. */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const org = await orgInfo(member.organizationId);
  if (!org || !isAdminOf(org, member.userId)) return NextResponse.json({ error: "관리자만 Slack에 추가할 수 있어요." }, { status: 403 });
  if (await getSlackApp(member.organizationId)) return NextResponse.json({ error: "이미 Slack 앱이 연결돼 있어요." }, { status: 409 });
  const global = await getGlobalApp();
  if (!global) return NextResponse.json({ error: "Arca Slack 앱이 아직 준비되지 않았어요." }, { status: 503 });
  const url = new URL("https://slack.com/oauth/v2/authorize");
  url.searchParams.set("client_id", global.clientId);
  url.searchParams.set("scope", SLACK_BOT_SCOPES.join(","));
  url.searchParams.set("user_scope", SLACK_USER_SCOPES.join(","));
  url.searchParams.set("redirect_uri", slackRedirectUri(request.nextUrl.origin));
  url.searchParams.set("state", signState(member.userId, member.organizationId, true));
  return NextResponse.json({ url: url.toString() });
}
