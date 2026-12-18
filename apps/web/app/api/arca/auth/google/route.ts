import { randomBytes } from "node:crypto";
import { NextRequest, NextResponse } from "next/server";

import { buildGoogleAuthUrl, hasGoogleOAuth } from "@/lib/arca/google";
import { verifyDeviceToken } from "@/lib/arca/device";
import { isCode, JOIN_COOKIE, normalizeCode } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

const STATE_COOKIE = "arca_google_oauth";
const STATE_TTL_SECONDS = 5 * 60;

/**
 * Step 1 of Google sign-in: redirect to Google's consent screen.
 *
 * Mirrors `auth/request`'s magic link: an optional `device` token is
 * verified now (not trusted later off a client-supplied value) and carried
 * through the round trip in an httpOnly cookie alongside a CSRF nonce, so
 * the callback claims whatever device was recorded here rather than
 * whatever a redirect's query string claims.
 */
export async function GET(request: NextRequest) {
  if (!hasGoogleOAuth()) {
    return NextResponse.json({ error: "Google sign-in is not configured." }, { status: 503 });
  }

  // Google only accepts the callback on the registered host. Another alias of
  // this deployment (the apps shipped pointing at arca-nine.vercel.app) would
  // get redirect_uri_mismatch — hop to the canonical host first, query intact.
  const canonical = process.env.ARCA_CANONICAL_ORIGIN?.trim() || "https://arca-the-zone-bio.vercel.app";
  const local = request.nextUrl.hostname === "localhost";
  if (!local && request.nextUrl.origin !== canonical) {
    return NextResponse.redirect(new URL(`${request.nextUrl.pathname}${request.nextUrl.search}`, canonical));
  }

  const deviceId = verifyDeviceToken(request.nextUrl.searchParams.get("device"));
  // Where to land after sign-in: the web app (default) or the Mac/iPhone
  // device-link step. Decided by an explicit flag, not by whether the browser
  // happens to have a cached device token from the public widget.
  // `native`: the iPhone/Mac app's in-app sign-in sheet, which waits for an
  // `arca://linked` redirect to close itself.
  const flowParam = request.nextUrl.searchParams.get("flow");
  // `desktop`: ARCA for Teams (Electron), same as `native` but its own
  // `arca-teams://` scheme so it never opens the ARCA Mac app instead.
  // `teams`: the ARCA for Teams web app at /teams (a normal web session).
  const flow = ["device", "native", "desktop", "teams"].includes(flowParam ?? "") ? flowParam! : "app";
  const state = randomBytes(24).toString("base64url");
  const redirectUri = `${request.nextUrl.origin}/api/arca/auth/google/callback`;

  const response = NextResponse.redirect(buildGoogleAuthUrl(redirectUri, state));
  // ARCA for Teams invite: `?join=CODE`, or the cookie the invite page set in
  // this browser (the desktop app signs in through the same default browser).
  const join = normalizeCode(request.nextUrl.searchParams.get("join") ?? request.cookies.get(JOIN_COOKIE)?.value ?? "");
  response.cookies.set(STATE_COOKIE, `${state}.${deviceId ?? ""}.${flow}.${isCode(join) ? join : ""}`, {
    httpOnly: true,
    secure: process.env.VERCEL_ENV === "production",
    sameSite: "lax",
    maxAge: STATE_TTL_SECONDS,
    path: "/",
  });
  return response;
}
