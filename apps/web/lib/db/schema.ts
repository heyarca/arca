/**
 * Multi-tenant schema for ARCA Cloud.
 *
 * One user belongs to exactly one organization (the tenant). That is
 * deliberately not a join table — this is a small team's app, not an
 * enterprise product, and a users.organization_id column upgrades to a
 * membership table later if multi-org-per-user ever matters.
 */

import { sql } from "drizzle-orm";
import {
  bigint,
  bigserial,
  boolean,
  check,
  doublePrecision,
  index,
  integer,
  jsonb,
  pgEnum,
  pgTable,
  primaryKey,
  real,
  text,
  timestamp,
  uniqueIndex,
  uuid,
  type AnyPgColumn,
} from "drizzle-orm/pg-core";

/** Mirrors the published pricing tiers: Companion $0, Second Self $19, ZONE for Teams $99. */
export const planEnum = pgEnum("plan", ["free", "pro", "team"]);

export const organizations = pgTable("organizations", {
  id: uuid("id").defaultRandom().primaryKey(),
  name: text("name").notNull(),
  plan: planEnum("plan").notNull().default("free"),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  /** Set by the weekly recap cron (Phase F) after a send — dedupes so a
   *  re-run within the same week (retry, manual trigger) doesn't double-send. */
  digestSentAt: timestamp("digest_sent_at", { withTimezone: true }),
  /** ARCA for Teams: who manages members and invites. Null on a solo org,
   *  whose one member is its admin. Plain uuid (no FK) to avoid an org↔user cycle. */
  adminUserId: uuid("admin_user_id"),
  /** ARCA for Teams invite code; signing in with it joins this org. */
  joinCode: text("join_code").unique(),
});

export const users = pgTable("users", {
  id: uuid("id").defaultRandom().primaryKey(),
  email: text("email").notNull().unique(),
  organizationId: uuid("organization_id")
    .notNull()
    .references(() => organizations.id),
  /** Set once the account signs in with Google (Phase A) — attaches to the
   *  same row as a magic-link account with the matching verified email. */
  googleId: text("google_id").unique(),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  /** Opts out of the weekly recap email (Phase F). Doesn't affect
   *  transactional mail (magic links, device-link confirmations). */
  digestOptOut: boolean("digest_opt_out").notNull().default(false),
});

/**
 * Anonymous device identities from `lib/arca/device.ts`. A row only exists
 * once a device has either made a metered call or been linked to an
 * account — issuing a token doesn't write here.
 *
 * `userId`/`organizationId` are null until the device is claimed (Phase 2's
 * "exchange"). A null-organization device is metered under the implicit
 * free tier, keyed by device id instead of tenant id.
 */
export const devices = pgTable("devices", {
  id: text("id").primaryKey(),
  userId: uuid("user_id").references(() => users.id),
  organizationId: uuid("organization_id").references(() => organizations.id),
  claimedAt: timestamp("claimed_at", { withTimezone: true }),
  maxClaimEpoch: uuid("max_claim_epoch").notNull().defaultRandom(),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
});

export const usageKindEnum = pgEnum("usage_kind", [
  "chat",
  "transcribe",
  "delegate",
  // Traction events (IR Day 2026-09-21). Emitted by the apps through
  // POST /api/brain/events; aggregated by lib/brain/metrics.ts.
  "app_open",
  "meeting_captured",
  "proposal_shown",
  "proposal_approved",
  "proposal_rejected",
  "task_tossed",
  "loop_closed",
  "auto_executed",
  // Beta KPI loop (2026-09-29): cloud-metered realtime secrets, and the
  // talk → record → transcript → plan → execute funnel from the apps.
  "realtime",
  "chat_turn",
  "recording_started",
  "transcript_ready",
  "action_plan_ready",
  "execution_failed",
]);

/** Durable replacement for the single-line JSON logs `usage.ts` used to emit. */
export const usageEvents = pgTable(
  "usage_events",
  {
    id: bigserial("id", { mode: "number" }).primaryKey(),
    at: timestamp("at", { withTimezone: true }).notNull().defaultNow(),
    deviceId: text("device_id"),
    userId: uuid("user_id").references(() => users.id),
    organizationId: uuid("organization_id").references(() => organizations.id),
    /** ARCA Brain owner (`user:` / `device:` / `email:`), the same scope
     *  memory rows use — so traction can be cut per person even before a
     *  device is linked to an account. */
    owner: text("owner"),
    kind: usageKindEnum("kind").notNull(),
    model: text("model"),
    inputTokens: integer("input_tokens"),
    outputTokens: integer("output_tokens"),
    audioSeconds: real("audio_seconds"),
    ok: boolean("ok").notNull(),
    error: text("error"),
  },
  (table) => [
    // Quota/rate-limit checks and the metering key overall are both
    // "events for this subject since some time" — this index serves both.
    index("usage_events_org_at_idx").on(table.organizationId, table.at),
    index("usage_events_device_at_idx").on(table.deviceId, table.at),
    index("usage_events_owner_at_idx").on(table.owner, table.at),
  ],
);

// A device may have one active Sign in with Apple challenge. Only the hash is stored.
export const appleSignInChallenges = pgTable("apple_sign_in_challenges", {
  deviceId: text("device_id").primaryKey(),
  nonceHash: text("nonce_hash").notNull(),
  expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
}, (t) => [index("apple_sign_in_challenges_expires_at_idx").on(t.expiresAt)]);

/** Single-use magic-link sign-in tokens (Phase 2). Only the hash is stored. */
export const magicLinks = pgTable("magic_links", {
  id: uuid("id").defaultRandom().primaryKey(),
  email: text("email").notNull(),
  tokenHash: text("token_hash").notNull().unique(),
  /** Device claimed at request time, before the emailed link is ever clicked
   *  — a query-param deviceId on the callback would let anyone attach an
   *  arbitrary device to someone else's account. */
  deviceId: text("device_id"),
  expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
  consumedAt: timestamp("consumed_at", { withTimezone: true }),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
});

/**
 * ARCA Brain — the server-side memory substrate (docs/ARCA-BRAIN.md). Every
 * row is scoped by `owner` (see lib/brain/owner.ts), a free-form string like
 * "device:<id>" or "email:<addr>" — not a foreign key, since ownership can
 * predate any users/devices row existing.
 */

/** Append-only ledger of raw memory statements (Vellum's buffer.md). Never
 *  hard-deleted — `deletedAt` is the only removal path, and consolidation
 *  only ever sets `consolidatedAt`, it doesn't delete rows. */
export const memoryEntries = pgTable(
  "memory_entries",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    owner: text("owner").notNull(),
    text: text("text").notNull(),
    kind: text("kind").notNull().default("fact"),
    source: text("source").notNull().default("chat"),
    sourceRef: text("source_ref"),
    deviceId: text("device_id"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    consolidatedAt: timestamp("consolidated_at", { withTimezone: true }),
    deletedAt: timestamp("deleted_at", { withTimezone: true }),
  },
  (table) => [
    index("memory_entries_owner_created_idx").on(table.owner, table.createdAt),
    index("memory_entries_owner_consolidated_idx").on(table.owner, table.consolidatedAt),
  ],
);

/** Concept pages — the wiki article half of the substrate. Rewritten whole
 *  by consolidation, never patched in place. */
export const memoryPages = pgTable(
  "memory_pages",
  {
    owner: text("owner").notNull(),
    slug: text("slug").notNull(),
    title: text("title").notNull(),
    summary: text("summary").notNull(),
    body: text("body").notNull(),
    edges: text("edges").array().notNull().default([]),
    originDate: timestamp("origin_date", { withTimezone: true }),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
    /** Set on the one `people/<slug>` page bound to a `people` row
     *  (docs/ARCA-PEOPLE.md §5.7). Null for every other page, including
     *  `people/` pages consolidation wrote from a name nobody has met. */
    personId: uuid("person_id").references((): AnyPgColumn => people.id),
  },
  (table) => [
    primaryKey({ columns: [table.owner, table.slug] }),
    uniqueIndex("memory_pages_owner_person_uniq")
      .on(table.owner, table.personId)
      .where(sql`${table.personId} is not null`),
  ],
);

/** Always-injected aggregate views: essentials / threads / recent. */
export const memoryViews = pgTable(
  "memory_views",
  {
    owner: text("owner").notNull(),
    name: text("name").notNull(),
    body: text("body").notNull(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.owner, table.name] })],
);

/** Audit log for consolidation runs (cron and run-now). */
export const memoryRuns = pgTable("memory_runs", {
  id: bigserial("id", { mode: "number" }).primaryKey(),
  owner: text("owner").notNull(),
  startedAt: timestamp("started_at", { withTimezone: true }).notNull().defaultNow(),
  finishedAt: timestamp("finished_at", { withTimezone: true }),
  entriesCount: integer("entries_count").notNull().default(0),
  pagesWritten: integer("pages_written").notNull().default(0),
  ok: boolean("ok").notNull().default(false),
  error: text("error"),
});

/** Every build download or TestFlight hand-off that went through
 *  /api/arca/download or a signed beta link. Who (email when known), from
 *  where (Vercel geo headers, hashed IP), on what (user agent), and which
 *  artifact — the answer to "누가 어떻게 다운로드했나". */
export const downloads = pgTable(
  "downloads",
  {
    id: bigserial("id", { mode: "number" }).primaryKey(),
    at: timestamp("at", { withTimezone: true }).notNull().defaultNow(),
    /** mac-dmg | mac-zip | ios-testflight | beta-signed */
    target: text("target").notNull(),
    /** Resolved artifact URL at the time of the redirect. */
    url: text("url").notNull(),
    /** Known for signed beta links and signed-in web sessions; null otherwise. */
    email: text("email"),
    userId: uuid("user_id").references(() => users.id),
    deviceId: text("device_id"),
    /** ?src= on the link (landing section, email, tweet, ...). */
    source: text("source"),
    referer: text("referer"),
    userAgent: text("user_agent"),
    /** sha256(ip + daily salt) — enough to count unique machines, not to identify one. */
    ipHash: text("ip_hash"),
    country: text("country"),
    region: text("region"),
    city: text("city"),
  },
  (table) => [index("downloads_at_idx").on(table.at), index("downloads_email_idx").on(table.email)],
);

/* ------------------------------------------------------------------ *
 * Commitment loop (web app core loop, 2026-09-21)
 *   profile → capture → commitments → graph nodes → feedback rails
 * ------------------------------------------------------------------ */

export type ProfileSource = {
  kind: "google" | "gravatar" | "domain" | "user";
  label: string;
  url?: string;
  confidence: number;
};

/** Confirmed identity context. Only facts the user explicitly confirmed are
 *  written here — candidates live in the request/response, never in a row. */
export const profiles = pgTable("profiles", {
  userId: uuid("user_id").primaryKey().references(() => users.id),
  displayName: text("display_name"),
  headline: text("headline"),
  /** Role / team line from ARCA for Teams onboarding (free text). */
  role: text("role"),
  company: text("company"),
  companyUrl: text("company_url"),
  avatarUrl: text("avatar_url"),
  sources: jsonb("sources").$type<ProfileSource[]>().notNull().default([]),
  confirmedAt: timestamp("confirmed_at", { withTimezone: true }),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
});

/** Promise Packet lifecycle. */
export const commitmentStatusEnum = pgEnum("commitment_status", [
  "detected",
  "proposed",
  "accepted",
  "authorized",
  "in_progress",
  "evidence_submitted",
  "verified",
]);

export const commitments = pgTable(
  "commitments",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    userId: uuid("user_id").notNull().references(() => users.id),
    title: text("title").notNull(),
    counterpart: text("counterpart"),
    due: text("due"),
    /** The real-world result that closes this commitment. */
    outcome: text("outcome").notNull(),
    sourceQuote: text("source_quote"),
    sourceKind: text("source_kind").notNull().default("text"),
    sourceSummary: text("source_summary"),
    sourceTranscript: text("source_transcript"),
    status: commitmentStatusEnum("status").notNull().default("detected"),
    /** Drag-bounded delegation scope: inclusive node positions. Null = not scoped. */
    scopeStart: integer("scope_start"),
    scopeEnd: integer("scope_end"),
    /** ARCA for Teams board: set = shared with this organization (null = personal). */
    organizationId: uuid("organization_id").references(() => organizations.id),
    assigneeId: uuid("assignee_id").references(() => users.id),
    /** Where it came from, e.g. the recording a meeting fact belongs to. */
    sourceRef: text("source_ref"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
    /** The person this promise is to, when known (docs/ARCA-PEOPLE.md §5.5).
     *  `counterpart` stays as the display string. */
    personId: uuid("person_id").references((): AnyPgColumn => people.id),
  },
  (table) => [
    index("commitments_user_created_idx").on(table.userId, table.createdAt),
    index("commitments_org_created_idx").on(table.organizationId, table.createdAt),
    index("commitments_user_person_idx").on(table.userId, table.personId),
  ],
);

export const commitmentNodes = pgTable(
  "commitment_nodes",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    commitmentId: uuid("commitment_id").notNull().references(() => commitments.id),
    position: integer("position").notNull(),
    title: text("title").notNull(),
    /** start | draft | approve | send | wait | decision | outcome */
    kind: text("kind").notNull(),
    /** Boundary node: ARCA must ask before acting even inside the scope. */
    risky: boolean("risky").notNull().default(false),
    question: text("question"),
    /** pending | running | needs_approval | blocked | done | locked | rejected */
    status: text("status").notNull().default("pending"),
    /** LLM-produced artifact (e.g. the follow-up email draft). */
    artifact: text("artifact"),
    /** External evidence that locked this node (pasted reply, URL, approval). */
    evidence: text("evidence"),
    evidenceKind: text("evidence_kind"),
    evidenceAt: timestamp("evidence_at", { withTimezone: true }),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index("commitment_nodes_commitment_idx").on(table.commitmentId, table.position)],
);

/** Two separate rails. `rail` = consent (맡길 것 / 묻고 할 것 / 하지 말 것) or
 *  quality (내 기준에 맞았다 / 수정 필요). Never merged into one score. */
export const feedbackEvents = pgTable(
  "feedback_events",
  {
    id: bigserial("id", { mode: "number" }).primaryKey(),
    at: timestamp("at", { withTimezone: true }).notNull().defaultNow(),
    userId: uuid("user_id").notNull().references(() => users.id),
    commitmentId: uuid("commitment_id").references(() => commitments.id),
    nodeId: uuid("node_id").references(() => commitmentNodes.id),
    rail: text("rail").notNull(),
    value: text("value").notNull(),
    note: text("note"),
  },
  (table) => [index("feedback_events_user_at_idx").on(table.userId, table.at)],
);

/** ARCA for Teams: a meeting recorded in the desktop app. Transcribed through
 *  /api/arca/transcribe, summarized by the commitment extractor (Korean summary
 *  + action items). Action items become board tasks only when someone says so. */
export type MeetingActionItem = { title: string; due: string | null; counterpart: string | null; quote: string | null };

export const meetings = pgTable(
  "meetings",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    userId: uuid("user_id").notNull().references(() => users.id),
    organizationId: uuid("organization_id").references(() => organizations.id),
    title: text("title").notNull(),
    summary: text("summary").notNull(),
    actionItems: jsonb("action_items").$type<MeetingActionItem[]>().notNull().default([]),
    transcript: text("transcript").notNull(),
    durationSec: integer("duration_sec"),
    provider: text("provider"),
    startedAt: timestamp("started_at", { withTimezone: true }).notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index("meetings_user_started_idx").on(table.userId, table.startedAt)],
);

/** ARCA for Teams ↔ the customer's own in-house Slack app (one per org).
 *  The client secret is encrypted with lib/commitments/slack.ts's sealing key. */
export const slackApps = pgTable("slack_apps", {
  organizationId: uuid("organization_id").primaryKey().references(() => organizations.id),
  clientId: text("client_id").notNull(),
  clientSecret: text("client_secret").notNull(),
  /** Sealed; verifies Events API requests. Optional until events are turned on. */
  signingSecret: text("signing_secret"),
  teamId: text("team_id"),
  teamName: text("team_name"),
  /** <domain>.slack.com, for permalinks. */
  teamDomain: text("team_domain"),
  /** Sealed bot token, from the admin's own connect (which also installs the bot). */
  botToken: text("bot_token"),
  botUserId: text("bot_user_id"),
  /** Set once the bot has joined every public channel (channels:join). */
  botJoinedAt: timestamp("bot_joined_at", { withTimezone: true }),
  /** Our distributed "Add to Slack" app (credentials from env) instead of the customer's in-house app. */
  distributed: boolean("distributed").notNull().default(false),
  createdBy: uuid("created_by").references(() => users.id),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
});

/** A person's Slack user token (search:read), encrypted. One per user. */
export const slackConnections = pgTable("slack_connections", {
  userId: uuid("user_id").primaryKey().references(() => users.id),
  organizationId: uuid("organization_id").notNull().references(() => organizations.id),
  teamId: text("team_id").notNull(),
  teamName: text("team_name"),
  slackUserId: text("slack_user_id").notNull(),
  accessToken: text("access_token").notNull(),
  scope: text("scope"),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
});

/** Company Slack memory. Every conversation an ARCA member's token can see. */
export const slackConversations = pgTable(
  "slack_conversations",
  {
    organizationId: uuid("organization_id").notNull().references(() => organizations.id),
    channelId: text("channel_id").notNull(),
    name: text("name"),
    /** public | private | mpim | im — private/mpim/im are shown only to members (slack_conversation_access). */
    kind: text("kind").notNull(),
    historyCursor: text("history_cursor"),
    historyDone: boolean("history_done").notNull().default(false),
    /** The org's bot can read it (public channels it joined, private ones it was /invite'd to). */
    botReadable: boolean("bot_readable").notNull().default(false),
    error: text("error"),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [primaryKey({ columns: [t.organizationId, t.channelId] })],
);

/** Which ARCA users can see a conversation (their own token listed it, or an event was delivered to them). */
export const slackConversationAccess = pgTable(
  "slack_conversation_access",
  {
    organizationId: uuid("organization_id").notNull(),
    channelId: text("channel_id").notNull(),
    userId: uuid("user_id").notNull().references(() => users.id),
  },
  (t) => [primaryKey({ columns: [t.organizationId, t.channelId, t.userId] })],
);

export const slackMessages = pgTable(
  "slack_messages",
  {
    organizationId: uuid("organization_id").notNull(),
    channelId: text("channel_id").notNull(),
    ts: text("ts").notNull(),
    threadTs: text("thread_ts"),
    slackUserId: text("slack_user_id"),
    text: text("text").notNull(),
    replyCount: integer("reply_count").notNull().default(0),
    repliesDone: boolean("replies_done").notNull().default(true),
    at: timestamp("at", { withTimezone: true }).notNull(),
  },
  (t) => [primaryKey({ columns: [t.organizationId, t.channelId, t.ts] }), index("slack_messages_org_at_idx").on(t.organizationId, t.at)],
);

export const slackUsers = pgTable(
  "slack_users",
  {
    organizationId: uuid("organization_id").notNull(),
    slackUserId: text("slack_user_id").notNull(),
    name: text("name").notNull(),
  },
  (t) => [primaryKey({ columns: [t.organizationId, t.slackUserId] })],
);

/** One backfill per connected person: resumable, leased so two runners never overlap. */
export const slackBackfills = pgTable("slack_backfills", {
  userId: uuid("user_id").primaryKey().references(() => users.id),
  organizationId: uuid("organization_id").notNull(),
  status: text("status").notNull().default("queued"),
  usersCursor: text("users_cursor"),
  usersDone: boolean("users_done").notNull().default(false),
  listCursor: text("list_cursor"),
  listDone: boolean("list_done").notNull().default(false),
  messagesImported: integer("messages_imported").notNull().default(0),
  apiCalls: integer("api_calls").notNull().default(0),
  rateLimitHits: integer("rate_limit_hits").notNull().default(0),
  lastError: text("last_error"),
  retryAfter: timestamp("retry_after", { withTimezone: true }),
  leaseUntil: timestamp("lease_until", { withTimezone: true }),
  startedAt: timestamp("started_at", { withTimezone: true }).notNull().defaultNow(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  finishedAt: timestamp("finished_at", { withTimezone: true }),
});

/** One-time links where someone outside ARCA (e.g. the customer's Slack owner) pastes
 *  Slack app credentials. Only the token's hash is stored; single use, 24 hours. */
export const slackRegistrationLinks = pgTable("slack_registration_links", {
  tokenHash: text("token_hash").primaryKey(),
  /** org = that org's in-house app; distributed = our "Add to Slack" app. */
  kind: text("kind").notNull(),
  organizationId: uuid("organization_id").references(() => organizations.id),
  createdBy: uuid("created_by").references(() => users.id),
  expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
  usedAt: timestamp("used_at", { withTimezone: true }),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
});

/** Our own distributed Slack app (one row, id "default"); secrets sealed. */
export const slackGlobalApp = pgTable("slack_global_app", {
  id: text("id").primaryKey(),
  clientId: text("client_id").notNull(),
  clientSecret: text("client_secret").notNull(),
  signingSecret: text("signing_secret").notNull(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
});

/** The bot-side backfill, one per org: public channels and channels the bot was invited to. */
export const slackBotBackfills = pgTable("slack_bot_backfills", {
  organizationId: uuid("organization_id").primaryKey().references(() => organizations.id),
  status: text("status").notNull().default("queued"),
  usersCursor: text("users_cursor"),
  usersDone: boolean("users_done").notNull().default(false),
  listCursor: text("list_cursor"),
  listDone: boolean("list_done").notNull().default(false),
  messagesImported: integer("messages_imported").notNull().default(0),
  apiCalls: integer("api_calls").notNull().default(0),
  rateLimitHits: integer("rate_limit_hits").notNull().default(0),
  lastError: text("last_error"),
  retryAfter: timestamp("retry_after", { withTimezone: true }),
  leaseUntil: timestamp("lease_until", { withTimezone: true }),
  startedAt: timestamp("started_at", { withTimezone: true }).notNull().defaultNow(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  finishedAt: timestamp("finished_at", { withTimezone: true }),
});
/* ------------------------------------------------------------------ *
 * People (docs/ARCA-PEOPLE.md §4) — note-taker + CRM in one brain.
 * Owner-scoped exactly like memory_*: `owner` is lib/brain/owner.ts's
 * string, never a request field.
 * ------------------------------------------------------------------ */

export type SocialsMap = Record<string, string>;

/** One real person the owner has met. Contacts and places are columns, so
 *  a consolidation rewrite of the person's page can never drop them. */
export const people = pgTable(
  "people",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    owner: text("owner").notNull(),
    /** Bound page is `people/<slug>`. Frozen once that page exists. */
    slug: text("slug").notNull(),
    name: text("name").notNull(),
    company: text("company"),
    role: text("role"),
    bio: text("bio"),
    emails: text("emails").array().notNull().default(sql`'{}'::text[]`),
    phones: text("phones").array().notNull().default(sql`'{}'::text[]`),
    links: text("links").array().notNull().default(sql`'{}'::text[]`),
    socials: jsonb("socials").$type<SocialsMap>(),
    photoUrl: text("photo_url"),
    avatar: integer("avatar"),
    /** Derived: the latest non-null `encounters.recording_consent`. */
    recordingConsent: boolean("recording_consent"),
    firstMetAt: timestamp("first_met_at", { withTimezone: true }),
    lastMetAt: timestamp("last_met_at", { withTimezone: true }),
    encounterCount: integer("encounter_count").notNull().default(0),
    /** Set on the losing row of a merge. The row is kept so old links resolve. */
    mergedInto: uuid("merged_into").references((): AnyPgColumn => people.id),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex("people_owner_slug_live_uniq")
      .on(table.owner, table.slug)
      .where(sql`${table.mergedInto} is null`),
    index("people_owner_last_met_idx").on(table.owner, table.lastMetAt),
  ],
);

/** `Connection.personKey` from arca-connect, as rows — so a merge is a row
 *  move and a lookup is an index hit. kind: arca_owner | handle | email | phone. */
export const personIdentities = pgTable(
  "person_identities",
  {
    owner: text("owner").notNull(),
    kind: text("kind").notNull(),
    value: text("value").notNull(),
    personId: uuid("person_id")
      .notNull()
      .references(() => people.id),
  },
  (table) => [
    primaryKey({ columns: [table.owner, table.kind, table.value] }),
    index("person_identities_person_idx").on(table.personId),
  ],
);

/** One meeting with one person: when, where, how, and what they said about
 *  being remembered at that meeting. */
export const encounters = pgTable(
  "encounters",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    owner: text("owner").notNull(),
    personId: uuid("person_id")
      .notNull()
      .references(() => people.id),
    at: timestamp("at", { withTimezone: true }).notNull(),
    place: text("place"),
    placeLabel: text("place_label"),
    lat: doublePrecision("lat"),
    lng: doublePrecision("lng"),
    /** ring | card | qr | link | meeting | chat | manual */
    via: text("via").notNull(),
    /** connect | ring-web | meeting | chat | manual */
    source: text("source").notNull(),
    sourceRef: text("source_ref"),
    /** null = not asked at this encounter. */
    recordingConsent: boolean("recording_consent"),
    note: text("note"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index("encounters_owner_person_at_idx").on(table.owner, table.personId, table.at),
    // A client retrying the same exchange or meeting must not add a second
    // encounter. Person is part of the key: one meeting can include two people.
    uniqueIndex("encounters_dedupe_uniq")
      .on(table.owner, table.personId, table.source, table.sourceRef)
      .where(sql`${table.sourceRef} is not null`),
  ],
);

/** Which people a memory entry is about. Many-to-many: one meeting fact can
 *  be about two people. No owner column — the entry carries it. */
export const memoryEntryPeople = pgTable(
  "memory_entry_people",
  {
    entryId: uuid("entry_id")
      .notNull()
      .references(() => memoryEntries.id),
    personId: uuid("person_id")
      .notNull()
      .references(() => people.id),
  },
  (table) => [
    primaryKey({ columns: [table.entryId, table.personId] }),
    index("memory_entry_people_person_idx").on(table.personId),
  ],
);

/** Which ARCA Connect relay owner this brain owner is (docs/ARCA-PEOPLE.md
 *  §3). Lets the people API recognise "that card is me". */
export const connectHandles = pgTable(
  "connect_handles",
  {
    owner: text("owner").notNull(),
    handle: text("handle").notNull(),
    relayOwnerId: text("relay_owner_id").notNull(),
    linkedAt: timestamp("linked_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.owner, table.relayOwnerId] })],
);

// Arca Max (M1): append-only event log + projects + runners. See docs/max and drizzle/0009_arca_max.sql.
export const maxProjects = pgTable("max_projects", {
  id: text("id").notNull(), // slug, e.g. "ring"
  userId: uuid("user_id").notNull().references(() => users.id),
  name: text("name").notNull(),
  aliases: jsonb("aliases").$type<string[]>().notNull().default([]),
  summary: text("summary").notNull().default(""),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
}, (t) => [primaryKey({ name: "max_projects_pkey", columns: [t.userId, t.id] })]);

export const maxEvents = pgTable(
  "max_events",
  {
    id: bigserial("id", { mode: "number" }).primaryKey(),
    userId: uuid("user_id").notNull().references(() => users.id),
    projectId: text("project_id"),
    kind: text("kind").notNull(),
    actor: text("actor").notNull(),
    payload: jsonb("payload").$type<Record<string, unknown>>().notNull(),
    refs: jsonb("refs").$type<string[]>().notNull().default([]),
    clientId: text("client_id"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [
    index("max_events_user_id_idx").on(t.userId, t.id),
    uniqueIndex("max_events_client_uq").on(t.userId, t.clientId).where(sql`client_id IS NOT NULL`),
  ],
);

export const maxRunners = pgTable("max_runners", {
  id: text("id").primaryKey(), // device id of the runner
  userId: uuid("user_id").notNull().references(() => users.id),
  caps: jsonb("caps").$type<string[]>().notNull().default([]),
  lastSeen: timestamp("last_seen", { withTimezone: true }).notNull().defaultNow(),
  credentialHash: text("credential_hash"), // null until explicitly provisioned
  credentialGeneration: uuid("credential_generation").notNull().defaultRandom(),
}, (t) => [check("max_runners_credential_hash_check", sql`${t.credentialHash} ~ '^[a-f0-9]{64}$'`)]);

/**
 * Free-tier enrollments (`/api/arca/cloud/enroll`): one row per device handed
 * a grant, so a renewal is told apart from a new identity and new identities
 * can be counted per IP hash and per day. Created on first use by
 * lib/arca/enrollments.ts (mirrors drizzle/0010_cloud_enrollments.sql).
 */
export const cloudEnrollments = pgTable(
  "cloud_enrollments",
  {
    deviceId: text("device_id").primaryKey(),
    /** sha256(ip + UTC day + server secret) — counts, can't identify. */
    ipHash: text("ip_hash"),
    platform: text("platform"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    lastEnrolledAt: timestamp("last_enrolled_at", { withTimezone: true }).notNull().defaultNow(),
    enrollCount: integer("enroll_count").notNull().default(1),
  },
  (table) => [
    index("cloud_enrollments_ip_created_idx").on(table.ipHash, table.createdAt),
    index("cloud_enrollments_created_idx").on(table.createdAt),
  ],
);

// Cloud memory. Only metadata and opaque IDs are queryable.
export const memoryKeys = pgTable("memory_keys", {
  owner: text("owner").primaryKey(),
  epoch: uuid("epoch").notNull(),
  writer: text("writer").notNull(),
  wrappedKey: text("wrapped_key").notNull(),
  lastWakeAt: timestamp("last_wake_at", { withTimezone: true }),
  change: bigint("change", { mode: "number" }).notNull().default(0),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
}).enableRLS();

export const memoryRecords = pgTable("memory_records", {
  owner: text("owner").notNull().references(() => memoryKeys.owner, { onDelete: "cascade" }),
  kind: text("kind").notNull(),
  id: text("id").notNull(),
  revision: bigint("revision", { mode: "number" }).notNull(),
  change: bigint("change", { mode: "number" }).notNull(),
  wakeAt: timestamp("wake_at", { withTimezone: true }),
  notifiedWakeAt: timestamp("notified_wake_at", { withTimezone: true }),
  body: text("body"),
  deletedAt: timestamp("deleted_at", { withTimezone: true }),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  primaryKey({ columns: [t.owner, t.kind, t.id] }),
  uniqueIndex("memory_records_change_idx").on(t.owner, t.change),
  index("memory_records_wake_idx").on(t.wakeAt).where(sql`${t.wakeAt} is not null`),
  check("memory_records_check", sql`(${t.body} is null) = (${t.deletedAt} is not null)`),
]).enableRLS();

export const memoryAnswers = pgTable("memory_answers", {
  owner: text("owner").notNull().references(() => memoryKeys.owner, { onDelete: "cascade" }),
  id: text("id").notNull(),
  body: text("body").notNull(),
  createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
}, (t) => [primaryKey({ columns: [t.owner, t.id] })]).enableRLS();

export const memoryReads = pgTable("memory_reads", {
  owner: text("owner").notNull(),
  at: timestamp("at", { withTimezone: true }).notNull().default(sql`clock_timestamp()`),
  who: text("who").notNull(),
  why: text("why").notNull(),
  count: integer("count").notNull(),
}, (t) => [index("memory_reads_owner_at_idx").on(t.owner, t.at)]).enableRLS();
