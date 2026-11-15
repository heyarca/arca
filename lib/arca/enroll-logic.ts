/**
 * Pure rules for free-tier enrollment (`/api/arca/cloud/enroll`), kept free
 * of DB and Next imports so `node --test` loads them directly.
 *
 * Enrollment used to hand any well-formed deviceId a fresh one-year grant, no
 * questions asked — a loop over random UUIDs was an unlimited supply of free
 * ARCA Cloud identities on THE ZONE's OpenAI key. The gate now:
 *  - re-issues freely for a device it already knows (renewal, reinstall race),
 *  - admits at most N *new* devices per client IP per UTC day,
 *  - admits at most M new devices per UTC day overall (circuit breaker),
 *  - and keeps the grant length tunable (ARCA_FREE_GRANT_DAYS).
 *
 * The grant stays 365 days by default on purpose: shipped app builds never
 * renew a grant (`ArcaCloud.enrollIfNeeded` returns early whenever any token
 * is stored, expired or not), so a short grant would brick every new install
 * when it lapsed. The app change in this PR renews a free grant inside its
 * last 30 days; once that build is on TestFlight, set ARCA_FREE_GRANT_DAYS=30.
 * Spend per grant is bounded by the monthly transcription cap either way.
 */

import { createHash } from "node:crypto";

export const DEFAULT_FREE_GRANT_DAYS = 365;
export const DEFAULT_ENROLL_PER_IP_DAY = 10;
export const DEFAULT_ENROLL_PER_DAY = 100;

export function positiveInt(raw: string | undefined, fallback: number): number {
  const n = Number(raw?.trim());
  return Number.isInteger(n) && n > 0 ? n : fallback;
}

/** Midnight UTC of `now`'s day — the window the per-IP and global counts use. */
export function utcDayStart(now: Date = new Date()): Date {
  return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()));
}

/**
 * The caller's IP as Vercel's edge reports it. `x-real-ip` is set by Vercel
 * itself; `x-forwarded-for`'s first hop is the fallback for local runs.
 */
export function clientIp(headers: Headers): string | null {
  const ip = headers.get("x-real-ip")?.trim() || headers.get("x-forwarded-for")?.split(",")[0]?.trim() || "";
  return ip || null;
}

/**
 * sha256(ip | UTC day | pepper): stable within the counting window, useless
 * across days and without the server secret — enough to count, not to track.
 */
export function enrollIpHash(ip: string | null, pepper: string, now: Date = new Date()): string | null {
  if (!ip) return null;
  const day = utcDayStart(now).toISOString().slice(0, 10);
  return createHash("sha256").update(`${ip}|${day}|${pepper}`).digest("base64url").slice(0, 24);
}

export type EnrollDecision = "admit" | "ip_limited" | "day_limited";

export function decideEnrollment(input: {
  known: boolean;
  perIpToday: number;
  totalToday: number;
  perIpLimit: number;
  perDayLimit: number;
}): EnrollDecision {
  if (input.known) return "admit";
  if (input.perIpToday >= input.perIpLimit) return "ip_limited";
  if (input.totalToday >= input.perDayLimit) return "day_limited";
  return "admit";
}

export function enrollLimitedBody(decision: Exclude<EnrollDecision, "admit">) {
  return {
    error: {
      type: "rate_limit_error",
      code: decision === "ip_limited" ? "enroll_ip_limited" : "enroll_day_limited",
      message:
        decision === "ip_limited"
          ? "이 네트워크에서 오늘 새로 연결할 수 있는 기기 수를 넘었어요. 내일 다시 시도해 주세요."
          : "오늘 새로 연결할 수 있는 기기 수를 넘었어요. 내일 다시 시도해 주세요.",
    },
  };
}
