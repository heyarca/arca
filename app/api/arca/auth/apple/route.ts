import { NextRequest, NextResponse } from "next/server";

import { linkOrCreateAppleUser, verifyAppleIdentityToken } from "@/lib/arca/apple";
import { verifyDeviceToken } from "@/lib/arca/device";
import { claimDevice } from "@/lib/arca/identity";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/**
 * Sign in with Apple from the iPhone/Mac app. Body: `{ identityToken, device }`.
 * The identity token is verified against Apple's keys (issuer, audience =
 * our bundle IDs, signature); the device token is verified here, not trusted.
 * On success this device belongs to the account, like the Google callback.
 */
export async function POST(request: NextRequest) {
  let body: { identityToken?: unknown; device?: unknown };
  try {
    body = await request.json();
  } catch {
    return NextResponse.json({ error: "bad_request" }, { status: 400 });
  }
  if (typeof body.identityToken !== "string" || !body.identityToken) {
    return NextResponse.json({ error: "bad_request" }, { status: 400 });
  }
  const deviceId = verifyDeviceToken(typeof body.device === "string" ? body.device : null);
  if (!deviceId) return NextResponse.json({ error: "device_required" }, { status: 401 });

  let identity;
  try {
    identity = await verifyAppleIdentityToken(body.identityToken);
  } catch {
    return NextResponse.json({ error: "apple_token_invalid" }, { status: 401 });
  }
  try {
    const linked = await linkOrCreateAppleUser(identity);
    await claimDevice(deviceId, linked.userId, linked.organizationId);
    return NextResponse.json({ email: linked.email });
  } catch (err) {
    console.error("arca.auth.apple_failed", err instanceof Error ? err.message : err);
    return NextResponse.json({ error: "server_error" }, { status: 500 });
  }
}
