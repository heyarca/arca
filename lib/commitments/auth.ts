import { NextResponse } from "next/server";

import { deviceIdFromRequest } from "@/lib/arca/device";
import { deviceAccount } from "@/lib/arca/identity";
import { sessionFromRequest, type SessionClaims } from "@/lib/arca/session";
import { currentOrgId } from "./org";

/** Session-only guard for the commitment loop (no device tokens here — the
 *  loop is per-person and the web app is the only client). */
export async function requireSession(request: Request): Promise<SessionClaims | NextResponse> {
  const session = await sessionFromRequest(request);
  if (!session) return NextResponse.json({ error: "Not signed in." }, { status: 401 });
  return session;
}

export function isResponse(x: unknown): x is NextResponse {
  return x instanceof NextResponse;
}

/** Board access: a web session, or a desktop install whose device token is
 *  linked to an account. An unlinked device has no organization yet → 401. */
export async function requireMember(request: Request): Promise<{ userId: string; organizationId: string } | NextResponse> {
  const session = await sessionFromRequest(request);
  const deviceId = session ? null : deviceIdFromRequest(request);
  const userId = session?.userId ?? (deviceId ? (await deviceAccount(deviceId))?.userId : null);
  if (!userId) return NextResponse.json({ error: "Not signed in." }, { status: 401 });
  // The org comes from the users row, not the session claims: a join or a
  // removal must take effect on the next request, not when the cookie expires.
  const organizationId = await currentOrgId(userId);
  if (!organizationId) return NextResponse.json({ error: "Not signed in." }, { status: 401 });
  return { userId, organizationId };
}
