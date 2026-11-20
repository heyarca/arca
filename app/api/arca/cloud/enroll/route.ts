export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { dbErrorText } from "@/lib/arca/db-error";
import { existingProviderDevice, issueProviderGrant } from "@/lib/arca/provider-grants";
import { deviceIdFromRequest } from "@/lib/arca/device";
import { enrollmentEmail, enrollmentIdForDevice, inviteCode, isFreeTier, parseInvite } from "@/lib/cloud";
import {
  DEFAULT_ENROLL_PER_DAY,
  DEFAULT_ENROLL_PER_IP_DAY,
  DEFAULT_FREE_GRANT_DAYS,
  clientIp,
  enrollLimitedBody,
  positiveInt,
} from "@/lib/arca/enroll-logic";
import { enrollDevice } from "@/lib/arca/enrollments";

// A verified device token proves possession of the install credential. It
// does not confer access to an account, old synthetic identity or paid plan.
export async function POST(req: Request): Promise<Response> {
  let body: Record<string, unknown> | null;
  try {
    body = (await req.json()) as Record<string, unknown>;
  } catch {
    return Response.json({ error: { message: "invalid json" } }, { status: 400 });
  }
  const deviceId = deviceIdFromRequest(req);
  if (!deviceId) {
    return Response.json({ error: { code: "enrollment_upgrade_required", message: "Update ARCA to enroll or renew this device." } }, {
      status: 426, headers: { "cache-control": "no-store" },
    });
  }
  const platform = typeof body?.platform === "string" ? body.platform.slice(0, 16) : null;
  const email = enrollmentEmail(deviceId);
  const existing = parseInvite(req.headers.get("x-arca-token") ?? req.headers.get("x-api-key"));
  if (existing && isFreeTier(existing.email) && existing.email !== email && existingProviderDevice(existing.email) !== deviceId) {
    // No trusted mapping exists from a historical free-grant identity to d1.
    // Keep that grant usable until expiry without issuing a fresh allowance.
    return Response.json({ error: { code: "enrollment_recovery_required", message: "This cloud grant needs account recovery before it can be renewed." } }, {
      status: 409, headers: { "cache-control": "no-store" },
    });
  }

  let grant: Awaited<ReturnType<typeof issueProviderGrant>>;
  try {
    const decision = await enrollDevice({
      deviceId: enrollmentIdForDevice(deviceId),
      platform,
      ip: clientIp(req.headers),
      ipPepper: process.env.ARCA_DEVICE_SECRET ?? process.env.ARCA_BETA_SIGNING_SECRET ?? "",
      perIpLimit: positiveInt(process.env.ARCA_ENROLL_PER_IP_DAY, DEFAULT_ENROLL_PER_IP_DAY),
      perDayLimit: positiveInt(process.env.ARCA_ENROLL_PER_DAY, DEFAULT_ENROLL_PER_DAY),
    });
    if (decision !== "admit") {
      return Response.json(enrollLimitedBody(decision), {
        status: 429,
        headers: { "cache-control": "no-store", "retry-after": "3600" },
      });
    }
    grant = await issueProviderGrant(deviceId, positiveInt(process.env.ARCA_FREE_GRANT_DAYS, DEFAULT_FREE_GRANT_DAYS));
  } catch (err) {
    console.error("arca.enroll.gate_failed", dbErrorText(err));
    return Response.json({ error: { type: "api_error", message: "ARCA Cloud enrollment is temporarily unavailable." } }, {
      status: 503, headers: { "cache-control": "no-store", "retry-after": "30" },
    });
  }

  return Response.json(
    { code: inviteCode(grant.email, grant.exp, grant.sig), email: grant.email, expiresAt: grant.exp },
    { headers: { "cache-control": "no-store" } },
  );
}
