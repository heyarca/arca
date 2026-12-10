// The Arca cloud profile routes for the Electron main process: the signed-in
// owner reads and saves `api/arca/profile` with the stored device credential.
// The renderer asks through IPC; the credential never crosses the context
// bridge. The endpoint contract mirrors the Rust arca-profile client: one
// GET/PUT route, a camelCase reply of `{profile: ...}` where null means
// "nothing saved yet", a 2 MiB reply cap, and empty required fields going out
// as null because the cloud's PUT replaces the row wholesale.

import { parseOrigin } from "./data/electronSignIn";

export const PROFILE_BODY_LIMIT = 2 * 1024 * 1024;
export const PROFILE_TIMEOUT_MS = 15_000;

/// The token shape of a device credential (d1.<id>.<signature>).
const DEVICE_TOKEN = /^d1\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/;
const FIELD_LIMIT = 200;
const URL_LIMIT = 2048;

export type ProfileCloudResult =
  | { kind: "ok"; status: number; body: string }
  | { kind: "notLinked" }
  | { kind: "tooLarge" };

export type ProfileCloudOperation = "read" | "save";

/// The token of a stored sign-in record; null when there is none or the
/// record carries no device token (the main process wrote that record, but
/// stays defensive about its shape).
export function profileToken(record: string | null): string | null {
  if (!record) return null;
  let value: unknown;
  try { value = JSON.parse(record); } catch { return null; }
  const token = value && typeof value === "object" && "token" in value ? value.token : null;
  return typeof token === "string" && token.length < 1024 && DEVICE_TOKEN.test(token) ? token : null;
}

export function isEditableProfile(profile: unknown): boolean {
  if (!profile || typeof profile !== "object") return false;
  const row = profile as Record<string, unknown>;
  const text = (value: unknown) => typeof value === "string" && value.length <= FIELD_LIMIT;
  const url = (value: unknown) => value === null || (typeof value === "string" && value.length <= URL_LIMIT);
  return text(row.displayName) && text(row.headline) && text(row.company) && text(row.avatarUrl ?? "") &&
    url(row.companyUrl ?? null) && (row.sources === undefined || Array.isArray(row.sources));
}

/// The PUT body: the cloud replaces the row wholesale, so the pass-through
/// fields ride along and empty fields go out as null, like the Swift client.
export function profileSaveBody(profile: unknown): string {
  const row = (profile ?? {}) as Record<string, unknown>;
  const trimmed = (value: unknown): string | null => {
    const text = typeof value === "string" ? value.trim() : "";
    return text === "" ? null : text;
  };
  const companyUrl = row.companyUrl;
  return JSON.stringify({
    displayName: trimmed(row.displayName),
    headline: trimmed(row.headline),
    company: trimmed(row.company),
    companyUrl: typeof companyUrl === "string" && companyUrl.trim() !== "" ? companyUrl.trim() : null,
    avatarUrl: trimmed(row.avatarUrl),
    sources: Array.isArray(row.sources) ? row.sources.slice(0, 50) : [],
  });
}

/// One authenticated profile request. Invalid origins and payloads are
/// programming errors and throw; the reply is passed through raw so the
/// renderer owns the CloudProfile parsing and its typed failures.
export async function profileCloudRequest(
  operation: ProfileCloudOperation,
  origin: string,
  token: string,
  profile: unknown,
  transport: typeof fetch = fetch,
): Promise<ProfileCloudResult> {
  const target = parseOrigin(origin);
  if (target === null) throw new Error("invalid profile origin");
  if (operation === "save" && !isEditableProfile(profile)) throw new Error("invalid profile");
  const init: RequestInit = operation === "read"
    ? { method: "GET", headers: { "x-arca-device": token }, redirect: "error", signal: AbortSignal.timeout(PROFILE_TIMEOUT_MS) }
    : {
      method: "PUT",
      headers: { "x-arca-device": token, "content-type": "application/json" },
      redirect: "error",
      signal: AbortSignal.timeout(PROFILE_TIMEOUT_MS),
      body: profileSaveBody(profile),
    };
  const response = await transport(target + "/api/arca/profile", init);
  const body = await response.text();
  if (Buffer.byteLength(body, "utf8") > PROFILE_BODY_LIMIT) return { kind: "tooLarge" };
  return { kind: "ok", status: response.status, body };
}
