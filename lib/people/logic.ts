// Pure functions for ARCA People — no I/O, so lib/people/logic.test.ts covers
// them without a database. docs/ARCA-PEOPLE.md §4–§5.
//
// Imports stay relative with explicit extensions so `node --test` can load
// this file directly, the same way lib/brain/logic.test.ts loads its module.

export type IdentityKind = "arca_owner" | "handle" | "email" | "phone";

export interface Identity {
  kind: IdentityKind;
  value: string;
}

/** Identity kinds that may auto-match two records as one person (§5.2).
 *  Names are deliberately absent: a name match is only ever a suggestion. */
export const MATCHING_KINDS: readonly IdentityKind[] = ["arca_owner", "handle", "email", "phone"];

/** arca-connect's handle rule (Shared/Model.swift `Profile.validHandle`). */
const HANDLE_REGEX = /^[a-z0-9][a-z0-9_-]{0,31}$/;
const EMAIL_REGEX = /^[^\s@]{1,64}@[^\s@]{1,190}\.[^\s@]{2,}$/;

export function normalizeEmail(raw: string | null | undefined): string | null {
  const v = raw?.trim().toLowerCase() ?? "";
  return EMAIL_REGEX.test(v) ? v : null;
}

/**
 * Digits only, with Korean local numbers rewritten to their +82 form, so the
 * ring form's "+82 10-1234-5678" and a typed "010-1234-5678" are one
 * identity. ARCA's users are in Korea (every surface defaults to ko-KR); a
 * leading "+" always means the caller already gave a country code, so only
 * un-prefixed numbers that look like Korean trunk-prefixed numbers are
 * rewritten. Returns null for anything too short to identify a person.
 */
export function normalizePhone(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim() ?? "";
  // Only phone punctuation around the digits. "call 010-…" or "ext. 12" is
  // not a phone number, and stripping the letters would let free text from
  // the public form match a real person's number.
  if (!/^\+?[0-9 ().\-]+$/.test(trimmed)) return null;
  const digits = trimmed.replace(/\D/g, "");
  if (digits.length < 7 || digits.length > 15) return null;
  if (!trimmed.startsWith("+") && digits.startsWith("0") && digits.length >= 9 && digits.length <= 11) {
    return `82${digits.slice(1)}`;
  }
  return digits;
}

export function normalizeHandle(raw: string | null | undefined): string | null {
  const v = raw?.trim().toLowerCase() ?? "";
  return HANDLE_REGEX.test(v) ? v : null;
}

/** Relay owner ids are server-minted UUIDs; anything else is not one. */
export function normalizeArcaOwner(raw: string | null | undefined): string | null {
  const v = raw?.trim().toLowerCase() ?? "";
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v) ? v : null;
}

export function normalizeIdentity(kind: IdentityKind, raw: string | null | undefined): string | null {
  switch (kind) {
    case "arca_owner":
      return normalizeArcaOwner(raw);
    case "handle":
      return normalizeHandle(raw);
    case "email":
      return normalizeEmail(raw);
    case "phone":
      return normalizePhone(raw);
  }
}

export interface IdentitySource {
  arcaOwner?: string | null;
  handle?: string | null;
  emails?: readonly string[] | null;
  phones?: readonly string[] | null;
}

/** Every identity a person record carries, normalized and de-duplicated, in
 *  match-priority order (arca_owner > handle > email > phone). */
export function identitiesOf(src: IdentitySource): Identity[] {
  const out: Identity[] = [];
  const seen = new Set<string>();
  const push = (kind: IdentityKind, raw: string | null | undefined) => {
    const value = normalizeIdentity(kind, raw);
    if (!value) return;
    const key = `${kind}:${value}`;
    if (seen.has(key)) return;
    seen.add(key);
    out.push({ kind, value });
  };
  push("arca_owner", src.arcaOwner);
  push("handle", src.handle);
  for (const e of src.emails ?? []) push("email", e);
  for (const p of src.phones ?? []) push("phone", p);
  return out;
}

/* ------------------------------------------------------------------ *
 * Slugs — the bound page is people/<slug> (§4 rules)
 * ------------------------------------------------------------------ */

/** Same segment grammar as lib/brain/logic.ts SLUG_REGEX, so every person
 *  slug is also a valid page slug. */
const SEGMENT_REGEX = /^[a-z0-9가-힣][a-z0-9가-힣-]*$/;
const MAX_SLUG = 80;
const PREFIX = "people/";

/** Longest suffix uniquePersonSlug can append: "-" plus the digits of the
 *  last candidate it tries. Kept in one place so the bound cannot drift. */
const MAX_SUFFIX_N = 9_999;
const SUFFIX_ROOM = `-${MAX_SUFFIX_N}`.length;

export function slugSegment(name: string): string {
  const seg = name
    .normalize("NFC")
    .toLowerCase()
    .replace(/[^a-z0-9가-힣]+/g, "-")
    .replace(/-+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, MAX_SLUG - PREFIX.length - SUFFIX_ROOM); // room for any suffix
  const trimmed = seg.replace(/-$/, "");
  return SEGMENT_REGEX.test(trimmed) ? trimmed : "person";
}

/** `people/<segment>`, suffixed `-2`, `-3`, … until it is not in `taken`.
 *  `taken` must hold live people slugs AND existing page slugs, so a new row
 *  never silently binds to a page someone else's name produced (§5.2). */
export function uniquePersonSlug(name: string, taken: ReadonlySet<string>): string {
  const base = `${PREFIX}${slugSegment(name)}`;
  if (!taken.has(base)) return base;
  for (let n = 2; n <= MAX_SUFFIX_N; n++) {
    const candidate = `${base}-${n}`;
    if (!taken.has(candidate)) return candidate;
  }
  throw new Error(`no free slug for ${base}`);
}

/** Rewrites `people/<from>` references to `people/<to>` in page text without
 *  touching longer slugs that merely start the same (`people/kim` must not
 *  rewrite `people/kim-cs`). */
export function rewriteSlugRefs(text: string, from: string, to: string): string {
  if (from === to) return text;
  const escaped = from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  // "/" blocks on the right too: `people/kim/team` is a different page, not
  // a reference to `people/kim` followed by text.
  const re = new RegExp(`(?<![a-z0-9가-힣/-])${escaped}(?![a-z0-9가-힣/-])`, "g");
  return text.replace(re, to);
}

/** Edges after a slug moves: renamed, de-duplicated, no self-edge. */
export function rewriteEdges(edges: readonly string[], from: string, to: string, self: string): string[] {
  const out: string[] = [];
  for (const e of edges) {
    const next = e === from ? to : e;
    if (next === self || out.includes(next)) continue;
    out.push(next);
  }
  return out;
}

/* ------------------------------------------------------------------ *
 * Record updates
 * ------------------------------------------------------------------ */

export function unionStrings(a: readonly string[], b: readonly string[] | null | undefined): string[] {
  const out = [...a];
  for (const v of b ?? []) {
    const t = v.trim();
    if (t && !out.includes(t)) out.push(t);
  }
  return out;
}

export interface PersonFields {
  name: string;
  company: string | null;
  role: string | null;
  bio: string | null;
  photoUrl: string | null;
  avatar: number | null;
  emails: string[];
  phones: string[];
  links: string[];
  socials: Record<string, string> | null;
}

export interface PersonInput {
  name?: string | null;
  company?: string | null;
  role?: string | null;
  bio?: string | null;
  photoUrl?: string | null;
  avatar?: number | null;
  emails?: readonly string[] | null;
  phones?: readonly string[] | null;
  links?: readonly string[] | null;
  socials?: Record<string, string> | null;
}

/**
 * `trusted` = the owner's own client (connect app, ARCA app, web) — a card a
 * person published replaces what we had, field by field, when the new value
 * is non-empty. `public` = the unauthenticated ring form (§5.3): it may only
 * add new contact array elements, never rewrite anything already there.
 *
 * The name is never changed by intake in either mode. An identity match
 * proves two records are one person, not that this surface spells the name
 * better ("Sora" from a meeting picker must not rename "Sora Lee"). Renames
 * go through the owner's explicit PATCH.
 */
export type IntakeMode = "trusted" | "public";

export function mergeIntake(existing: PersonFields, input: PersonInput, mode: IntakeMode): PersonFields {
  const next: PersonFields = {
    ...existing,
    emails: unionStrings(existing.emails, (input.emails ?? []).map((e) => normalizeEmail(e) ?? "").filter(Boolean)),
    phones: unionStrings(existing.phones, (input.phones ?? []).map((p) => normalizePhone(p) ?? "").filter(Boolean)),
    links: unionStrings(existing.links, input.links),
  };
  if (mode === "public") return next;

  const pick = (incoming: string | null | undefined, current: string | null) => {
    const t = incoming?.trim();
    return t ? t : current;
  };
  next.company = pick(input.company, existing.company);
  next.role = pick(input.role, existing.role);
  next.bio = pick(input.bio, existing.bio);
  next.photoUrl = pick(input.photoUrl, existing.photoUrl);
  if (typeof input.avatar === "number") next.avatar = input.avatar;
  if (input.socials && Object.keys(input.socials).length > 0) {
    next.socials = { ...(existing.socials ?? {}), ...input.socials };
  }
  return next;
}

export function fieldsFromInput(input: PersonInput & { name: string }): PersonFields {
  return mergeIntake(
    {
      name: input.name.trim(),
      company: null,
      role: null,
      bio: null,
      photoUrl: null,
      avatar: null,
      emails: [],
      phones: [],
      links: [],
      socials: null,
    },
    input,
    "trusted",
  );
}

/** Name used for review-only "same person?" suggestions: case, spacing and
 *  punctuation folded, so "Kim CS" and "kim  cs." meet. */
export function nameKey(name: string): string {
  return name.normalize("NFC").toLowerCase().replace(/[^a-z0-9가-힣]+/g, "");
}

/* ------------------------------------------------------------------ *
 * Encounters and consent (§5.1)
 * ------------------------------------------------------------------ */

export interface EncounterStat {
  at: Date;
  recordingConsent: boolean | null;
}

export interface EncounterRollup {
  firstMetAt: Date | null;
  lastMetAt: Date | null;
  encounterCount: number;
  recordingConsent: boolean | null;
}

/** Person-level rollup: counts and the latest non-null consent answer. */
export function rollupEncounters(rows: readonly EncounterStat[]): EncounterRollup {
  if (rows.length === 0) return { firstMetAt: null, lastMetAt: null, encounterCount: 0, recordingConsent: null };
  const sorted = [...rows].sort((a, b) => a.at.getTime() - b.at.getTime());
  let consent: boolean | null = null;
  for (const r of sorted) if (r.recordingConsent !== null) consent = r.recordingConsent;
  return {
    firstMetAt: sorted[0].at,
    lastMetAt: sorted[sorted.length - 1].at,
    encounterCount: sorted.length,
    recordingConsent: consent,
  };
}

/** Entry sources that carry what a person said. Contacts and encounters are
 *  never gated — the person handed those over. */
export const CONSENT_GATED_SOURCES: ReadonlySet<string> = new Set(["conversation", "meeting"]);

/** True when an entry must not be remembered: it repeats what someone said,
 *  and at least one person it is about answered "no". `null` (never asked)
 *  passes, as the note-taker works today. */
export function blockedByConsent(source: string, consents: readonly (boolean | null)[]): boolean {
  return CONSENT_GATED_SOURCES.has(source) && consents.some((c) => c === false);
}

/* ------------------------------------------------------------------ *
 * Commitments per person (§5.5)
 * ------------------------------------------------------------------ */

export type CommitmentBucket = "open" | "proposed" | "closed";

export function commitmentBucket(status: string): CommitmentBucket {
  switch (status) {
    case "accepted":
    case "authorized":
    case "in_progress":
    case "evidence_submitted":
      return "open";
    case "verified":
      return "closed";
    default:
      return "proposed";
  }
}

/* ------------------------------------------------------------------ *
 * Page merge (§5.4 step 3)
 * ------------------------------------------------------------------ */

export interface PageContent {
  slug: string;
  title: string;
  summary: string;
  body: string;
  edges: string[];
}

/** The winner keeps its title and slug; the loser's summary and body are
 *  appended under a marker so nothing is dropped. No cap is applied — the
 *  rebuild entry written alongside makes the next consolidation rewrite it. */
export function mergePageContent(winner: PageContent, loser: PageContent): PageContent {
  // The loser page is deleted, so every kept field that named it — in either
  // page — must name the winner instead.
  const fix = (t: string) => rewriteSlugRefs(t.trim(), loser.slug, winner.slug);
  const marker = `— merged from ${loser.slug} —`;
  const parts = [fix(winner.body), marker];
  if (loser.summary.trim()) parts.push(fix(loser.summary));
  if (loser.body.trim()) parts.push(fix(loser.body));
  const summary = fix(winner.summary) || fix(loser.summary);
  return {
    slug: winner.slug,
    title: winner.title || loser.title,
    summary,
    body: parts.filter(Boolean).join("\n\n"),
    edges: rewriteEdges([...winner.edges, ...loser.edges], loser.slug, winner.slug, winner.slug),
  };
}

/* ------------------------------------------------------------------ *
 * Consolidation guard (§5.7)
 * ------------------------------------------------------------------ */

/** Drops bound people pages from a consolidation's delete list. The model may
 *  rewrite a person's page; it may not delete it. */
export function guardBoundDeletes(
  deleteSlugs: readonly string[],
  boundSlugs: ReadonlySet<string>,
): { deleteSlugs: string[]; errors: string[] } {
  const kept: string[] = [];
  const errors: string[] = [];
  for (const slug of deleteSlugs) {
    if (boundSlugs.has(slug)) errors.push(`refused to delete bound person page: ${slug}`);
    else kept.push(slug);
  }
  return { deleteSlugs: kept, errors };
}

export interface PeopleIndexEntry {
  slug: string;
  name: string;
  company?: string | null;
  aliases?: readonly string[];
}

/** The "## 사람 인덱스" lines the consolidation prompt reads. */
export function renderPeopleIndex(rows: readonly PeopleIndexEntry[]): string {
  if (rows.length === 0) return "(없음)";
  return rows
    .map((p) => {
      const extra = [p.company?.trim(), ...(p.aliases ?? []).filter((a) => a && a !== p.name)].filter(Boolean);
      return `- ${p.slug} — ${p.name}${extra.length ? ` (${extra.join(", ")})` : ""}`;
    })
    .join("\n");
}
