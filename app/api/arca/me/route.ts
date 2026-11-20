import { NextRequest, NextResponse } from "next/server";

import { privateCredentials } from "@/lib/arca/private-credentials";
import { memberLifetimeStats } from "@/lib/arca/digest";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/**
 * Whoami, for both halves of the link loop.
 *
 * The web onboarding flow calls this with the `arca_session` cookie set by the
 * auth callbacks, so a client component can tell which step it's on without
 * holding the session token itself.
 *
 * The Swift app calls it with the `x-arca-device` token it minted on first
 * launch and nothing else — it has no session and never will, since the account
 * is created in a browser. Answering from a device token is what lets the app
 * show "linked as you@example.com" instead of asking the user whether the thing
 * they did on the web worked. An unclaimed device is a normal answer
 * (`linked: false`), not an error: that's every install before onboarding.
 *
 * Both linked paths can return the organization's "memory count" lifetime stats.
 */
export async function GET(request: NextRequest) {
  const identity = await privateCredentials(request);
  if (identity instanceof Response) return identity;
  const { session, deviceId, account: claim } = identity;
  const linkedDevice = deviceId && claim ? { id: deviceId, ...claim } : undefined;
  const principal = session ?? linkedDevice;
  if (!principal) {
    if (!deviceId) return NextResponse.json({ error: "Not signed in." }, { status: 401 });
    return NextResponse.json({ linked: false, deviceId });
  }

  try {
    const membership = await memberLifetimeStats(principal.userId, session ? undefined : linkedDevice);
    if (!membership) {
      const error = session ? "Not signed in." : "account_identity_conflict";
      return NextResponse.json({ error }, { status: session ? 401 : 403, headers: { "cache-control": "no-store" } });
    }
    return NextResponse.json({
      linked: true,
      userId: principal.userId,
      organizationId: membership.organizationId,
      email: session?.email ?? membership.email,
      stats: membership.stats,
      ...(session ? {} : { deviceId, plan: membership.plan }),
    });
  } catch {
    console.error("arca.me.membership_lookup_failed");
    return NextResponse.json({ error: "unavailable" }, { status: 503, headers: { "cache-control": "no-store" } });
  }
}
