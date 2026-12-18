import { appleSignInStore } from "@/lib/arca/apple";
import { deviceIdFromRequest } from "@/lib/arca/device";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

/** Starts an Apple-only sign-in attempt for an authenticated device. */
export async function POST(request: Request) {
  const deviceId = deviceIdFromRequest(request);
  if (!deviceId) return Response.json({ error: "device_required" }, { status: 401 });
  try {
    const nonce = await appleSignInStore().issueChallenge(deviceId);
    return Response.json({ nonce }, { headers: { "cache-control": "no-store" } });
  } catch {
    console.error("arca.auth.apple_challenge_failed");
    return Response.json({ error: "server_error" }, { status: 500 });
  }
}
