export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { dbErrorText } from "@/lib/arca/db-error";
import { signGrant } from "@/lib/beta";
import { FREE_TIER_DOMAIN, inviteCode } from "@/lib/cloud";
import { hasDatabase } from "@/lib/db/client";
import {
  DEFAULT_ENROLL_PER_DAY,
  DEFAULT_ENROLL_PER_IP_DAY,
  DEFAULT_FREE_GRANT_DAYS,
  clientIp,
  decideEnrollment,
  enrollIpHash,
  enrollLimitedBody,
  positiveInt,
  utcDayStart,
} from "@/lib/arca/enroll-logic";
import { ensureEnrollmentSchema, isKnownDevice, newEnrollmentCounts, recordEnrollment } from "@/lib/arca/enrollments";

// Free tier: an ARCA install enrolls its device and gets a signed grant back,
// no application, no approval. Same grant format as an invite code, so every
// cloud route already understands it; the messages route pins these to Sonnet.
//
// It used to be fully open with one-year grants — an unlimited supply of free
// identities for anyone looping over random device ids. Now a device the
// server already knows re-enrolls freely (renewal), a new one is admitted at
// most ARCA_ENROLL_PER_IP_DAY times per client IP per UTC day and
// ARCA_ENROLL_PER_DAY times overall, and grants last ARCA_FREE_GRANT_DAYS
// (365 until the renewing app build ships — see enroll-logic.ts). The monthly caps (lib/arca/monthly-limits.ts)
// bounds what one grant can spend.
export async function POST(req: Request): Promise<Response> {
  let body: Record<string, unknown>;
  try {
    body = (await req.json()) as Record<string, unknown>;
  } catch {
    return Response.json({ error: { message: "invalid json" } }, { status: 400 });
  }
  const deviceId = String(body.deviceId ?? "").trim().toLowerCase();
  if (!/^[a-z0-9-]{8,64}$/.test(deviceId)) {
    return Response.json({ error: { message: "deviceId must be 8–64 chars of [a-z0-9-]" } }, { status: 400 });
  }
  const platform = typeof body.platform === "string" ? body.platform.slice(0, 16) : null;

  if (hasDatabase()) {
    try {
      await ensureEnrollmentSchema();
      const ipHash = enrollIpHash(clientIp(req.headers), process.env.ARCA_DEVICE_SECRET ?? process.env.ARCA_BETA_SIGNING_SECRET ?? "");
      const known = await isKnownDevice(deviceId);
      const counts = known ? { perIp: 0, total: 0 } : await newEnrollmentCounts(ipHash, utcDayStart());
      const decision = decideEnrollment({
        known,
        perIpToday: counts.perIp,
        totalToday: counts.total,
        perIpLimit: positiveInt(process.env.ARCA_ENROLL_PER_IP_DAY, DEFAULT_ENROLL_PER_IP_DAY),
        perDayLimit: positiveInt(process.env.ARCA_ENROLL_PER_DAY, DEFAULT_ENROLL_PER_DAY),
      });
      if (decision !== "admit") {
        console.log(`arca.enroll.limited ${JSON.stringify({ decision, perIp: counts.perIp, total: counts.total })}`);
        return Response.json(enrollLimitedBody(decision), {
          status: 429,
          headers: { "cache-control": "no-store", "retry-after": "3600" },
        });
      }
      await recordEnrollment(deviceId, ipHash, platform);
    } catch (err) {
      // A DB hiccup must not lock new installs out entirely; the transcription
      // cap still bounds what an unrecorded grant can spend.
      console.error("arca.enroll.gate_failed", dbErrorText(err));
    }
  }

  const email = `dev-${deviceId}${FREE_TIER_DOMAIN}`;
  const grant = signGrant(email, positiveInt(process.env.ARCA_FREE_GRANT_DAYS, DEFAULT_FREE_GRANT_DAYS));
  return Response.json(
    { code: inviteCode(grant.email, grant.exp, grant.sig), email: grant.email, expiresAt: grant.exp },
    { headers: { "cache-control": "no-store" } },
  );
}
