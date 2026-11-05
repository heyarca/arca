import { NextRequest, NextResponse } from "next/server";

import { exchangeGoogleCode, linkOrCreateGoogleUser } from "@/lib/arca/google";
import { claimDevice } from "@/lib/arca/identity";
import { issueSession, setSessionCookie } from "@/lib/arca/session";
import { GOOGLE_HINT_COOKIE } from "@/lib/commitments/identity";
import { JOIN_COOKIE, joinByCode } from "@/lib/commitments/org";
import { hasConfirmedProfile, seedProfileFromGoogle } from "@/lib/commitments/profile";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

const STATE_COOKIE = "arca_google_oauth";
const ONBOARDING = "/arca/onboarding";
const APP_HOME = "/arca/app";
const APP_ONBOARDING = "/arca/app/onboarding";
/** ARCA for Teams web app; it runs its own profile onboarding. */
const TEAMS = "/teams";

/**
 * Step 2 of Google sign-in: Google redirects back here with `code` + `state`.
 * Verifies the state cookie set in step 1 (CSRF), exchanges the code, then
 * routes through the same `issueSession()` path the magic link callback
 * uses. Hands off into the web onboarding flow via an httpOnly session
 * cookie + redirect, same treatment as the magic-link callback, so the
 * browser never dead-ends on raw JSON.
 */
export async function GET(request: NextRequest) {
  const cookieFlow = request.cookies.get(STATE_COOKIE)?.value.split(".")[2];
  const nativeScheme = cookieFlow === "native" ? "arca" : cookieFlow === "desktop" ? "arca-teams" : null;
  const errorRedirect = (code: string) => {
    const res = NextResponse.redirect(
      nativeScheme
        ? `${nativeScheme}://linked?error=${code}`
        : new URL(cookieFlow === "teams" ? `${TEAMS}?error=${code}` : `${ONBOARDING}?step=signin&error=${code}`, request.nextUrl.origin),
    );
    res.cookies.delete(STATE_COOKIE);
    return res;
  };

  const oauthError = request.nextUrl.searchParams.get("error");
  if (oauthError) {
    return errorRedirect("google_cancelled");
  }

  const code = request.nextUrl.searchParams.get("code");
  const state = request.nextUrl.searchParams.get("state");
  const cookie = request.cookies.get(STATE_COOKIE)?.value;
  if (!code || !state || !cookie) {
    return errorRedirect("google_state_expired");
  }

  const [expectedState, deviceId, flow, joinCode] = cookie.split(".");
  if (state !== expectedState) {
    return errorRedirect("google_state_mismatch");
  }

  const redirectUri = `${request.nextUrl.origin}/api/arca/auth/google/callback`;

  let identity;
  try {
    identity = await exchangeGoogleCode(code, redirectUri);
  } catch {
    return errorRedirect("google_exchange_failed");
  }

  // A DB blip in linking/session issuance must still land the user somewhere
  // with a way forward, not a raw 500 — same guard as the magic-link callback.
  try {
    const linked = await linkOrCreateGoogleUser(identity);

    // Invited: move into that org before the device and session are tied to one.
    let joined = false;
    if (joinCode) {
      try {
        linked.organizationId = (await joinByCode(linked.userId, joinCode)).id;
        joined = true;
      } catch (err) {
        console.error("arca.auth.google_join_failed", err instanceof Error ? err.message : err);
      }
    }

    // Profile seeding must never block sign-in.
    await seedProfileFromGoogle(linked.userId, identity).catch((err) =>
      console.error("arca.auth.google_profile_seed_failed", err instanceof Error ? err.message : err),
    );

    if (deviceId) {
      await claimDevice(deviceId, linked.userId, linked.organizationId);
    }

    const sessionToken = await issueSession({
      userId: linked.userId,
      organizationId: linked.organizationId,
      email: linked.email,
    });

    // Device-link flow (Mac/iPhone app) keeps its old destination; the web
    // app goes to identity onboarding until a profile is confirmed.
    let dest = flow === "device" ? `${ONBOARDING}?step=device` : flow === "teams" ? TEAMS : APP_ONBOARDING;
    if (flow !== "device" && flow !== "teams") {
      try {
        if (await hasConfirmedProfile(linked.userId)) dest = APP_HOME;
      } catch {
        /* fall through to onboarding */
      }
    }
    // The in-app sheet closes on `arca://`; the device is already claimed
    // above, so the app only needs to hear who signed in.
    const res = nativeScheme
      ? NextResponse.redirect(`${nativeScheme}://linked?${new URLSearchParams({
          email: linked.email ?? "",
          name: identity.name ?? "",
        })}`)
      : NextResponse.redirect(new URL(dest, request.nextUrl.origin));
    res.cookies.delete(STATE_COOKIE);
    if (joined) res.cookies.delete(JOIN_COOKIE);
    setSessionCookie(res, sessionToken);
    if (identity.name || identity.picture) {
      const hint = Buffer.from(JSON.stringify({ n: identity.name ?? null, p: identity.picture ?? null })).toString("base64url");
      res.cookies.set(GOOGLE_HINT_COOKIE, hint, {
        httpOnly: true,
        secure: process.env.VERCEL_ENV === "production",
        sameSite: "lax",
        maxAge: 15 * 60,
        path: "/",
      });
    }
    return res;
  } catch (err) {
    console.error("arca.auth.google_callback_failed", err instanceof Error ? err.message : err);
    return errorRedirect("server_error");
  }
}
