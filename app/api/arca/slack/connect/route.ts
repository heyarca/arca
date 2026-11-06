import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { getSlackApp, signState, SLACK_USER_SCOPES, slackRedirectUri } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** The Slack authorize URL for this person (the app opens it in a browser). */
export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const app = await getSlackApp(member.organizationId);
  if (!app) return NextResponse.json({ error: "팀 관리자가 아직 Slack 앱을 등록하지 않았어요." }, { status: 409 });
  const url = new URL("https://slack.com/oauth/v2/authorize");
  url.searchParams.set("client_id", app.clientId);
  url.searchParams.set("user_scope", SLACK_USER_SCOPES.join(","));
  // The bot is installed by the Slack app's owner (its token comes in through the
  // registration link) or by "Add to Slack"; a member's connect only asks for their own read access.
  url.searchParams.set("redirect_uri", slackRedirectUri(request.nextUrl.origin));
  url.searchParams.set("state", signState(member.userId, member.organizationId));
  if (app.teamId) url.searchParams.set("team", app.teamId);
  return NextResponse.json({ url: url.toString() });
}
