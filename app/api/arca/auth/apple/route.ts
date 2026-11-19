import { appleSignInStore, isAppleNonce, verifyAppleIdentityToken } from "@/lib/arca/apple";
import { verifyDeviceToken } from "@/lib/arca/device";
import { promoteClaimedDevice } from "@/lib/arca/identity";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** Complete an Apple sign-in from the same device that requested the challenge. */
export async function POST(request: Request) {
  const body = (await request.json().catch(() => null)) as { identityToken?: unknown; device?: unknown; nonce?: unknown } | null;
  if (!body || typeof body.identityToken !== "string" || !body.identityToken) {
    return Response.json({ error: "bad_request" }, { status: 400 });
  }
  if (body.nonce === undefined) {
    return Response.json({
      error: "client_upgrade_required",
      message: "Update ARCA to sign in with Apple, or use Google sign-in.",
    }, { status: 426 });
  }
  if (!isAppleNonce(body.nonce)) return Response.json({ error: "bad_request" }, { status: 400 });
  const deviceId = verifyDeviceToken(typeof body.device === "string" ? body.device : null);
  if (!deviceId) return Response.json({ error: "device_required" }, { status: 401 });

  let identity;
  try {
    identity = await verifyAppleIdentityToken(body.identityToken, body.nonce);
  } catch {
    return Response.json({ error: "apple_token_invalid" }, { status: 401 });
  }
  try {
    const linked = await appleSignInStore().linkDevice(deviceId, body.nonce, identity);
    if (!linked) return Response.json({ error: "apple_challenge_invalid" }, { status: 401 });
    await promoteClaimedDevice(deviceId, linked.userId);
    return Response.json({ email: linked.email }, { headers: { "cache-control": "no-store" } });
  } catch {
    console.error("arca.auth.apple_failed");
    return Response.json({ error: "server_error" }, { status: 500 });
  }
}
