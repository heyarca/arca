import type { ProfileSource } from "@/lib/db/schema";

export type ProfileFields = {
  displayName: string | null;
  avatarUrl: string | null;
  sources: ProfileSource[];
};

/**
 * Google sign-in only ever fills EMPTY cells. A name or photo the user already
 * has (typed by hand or kept from an earlier sign-in) is never overwritten.
 * Returns the fields to write, or null when there is nothing to change.
 */
export function mergeGoogleIntoProfile(
  existing: ProfileFields | null,
  google: { name?: string; picture?: string },
): ProfileFields | null {
  const name = google.name?.trim().slice(0, 120) || null;
  const picture = google.picture?.trim().slice(0, 500) || null;
  const current: ProfileFields = existing ?? { displayName: null, avatarUrl: null, sources: [] };

  const displayName = current.displayName?.trim() ? current.displayName : name;
  const avatarUrl = current.avatarUrl?.trim() ? current.avatarUrl : picture;
  const filled = displayName !== current.displayName || avatarUrl !== current.avatarUrl;
  if (!filled) return null;

  const hasGoogle = current.sources.some((s) => s.kind === "google");
  const sources: ProfileSource[] = hasGoogle
    ? current.sources
    : [...current.sources, { kind: "google", label: "Google 계정", confidence: 0.9 }];
  return { displayName, avatarUrl, sources };
}
