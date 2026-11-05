import { NextRequest, NextResponse } from "next/server";
import { z } from "zod";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { isAdminOf, orgInfo } from "@/lib/commitments/org";
import { deleteSlackApp, getSlackApp, saveSlackApp, slackManifest, slackRedirectUri } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

async function admin(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const org = await orgInfo(member.organizationId);
  if (!org || !isAdminOf(org, member.userId)) return NextResponse.json({ error: "관리자만 할 수 있어요." }, { status: 403 });
  return member;
}

/** The org's Slack app status, plus the manifest its Slack admin creates the app from. */
export async function GET(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const [app, org] = await Promise.all([getSlackApp(member.organizationId), orgInfo(member.organizationId)]);
  return NextResponse.json({
    configured: Boolean(app),
    teamName: app?.teamName ?? null,
    isAdmin: org ? isAdminOf(org, member.userId) : false,
    redirectUrl: slackRedirectUri(request.nextUrl.origin),
    manifest: slackManifest(request.nextUrl.origin),
  });
}

const Body = z.object({ clientId: z.string().trim().regex(/^\d+\.\d+$/, "Client ID 형식"), clientSecret: z.string().trim().regex(/^[0-9a-f]{20,64}$/i, "Client Secret 형식") });

export async function PUT(request: NextRequest) {
  const member = await admin(request);
  if (isResponse(member)) return member;
  const parsed = Body.safeParse(await request.json().catch(() => null));
  if (!parsed.success) return NextResponse.json({ error: "Slack 앱의 Client ID와 Client Secret을 확인해 주세요." }, { status: 400 });
  await saveSlackApp(member.organizationId, member.userId, parsed.data.clientId, parsed.data.clientSecret);
  return NextResponse.json({ ok: true });
}

export async function DELETE(request: NextRequest) {
  const member = await admin(request);
  if (isResponse(member)) return member;
  await deleteSlackApp(member.organizationId);
  return NextResponse.json({ ok: true });
}
