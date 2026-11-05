/**
 * Idempotent bootstrap for the commitment-loop tables. The Vercel deployment's
 * DATABASE_URL is not reachable from the dev machine, and drizzle migrations
 * are applied by hand in this repo, so the first request in each runtime
 * creates what's missing (CREATE ... IF NOT EXISTS). Mirrors
 * drizzle/0006_commitment_loop.sql exactly.
 */

import { sql } from "drizzle-orm";

import { db } from "@/lib/db/client";

let ready: Promise<void> | null = null;

const STATEMENTS = [
  `DO $$ BEGIN
     IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'commitment_status') THEN
       CREATE TYPE "public"."commitment_status" AS ENUM('detected','proposed','accepted','authorized','in_progress','evidence_submitted','verified');
     END IF;
   END $$;`,
  `CREATE TABLE IF NOT EXISTS "profiles" (
     "user_id" uuid PRIMARY KEY NOT NULL REFERENCES "public"."users"("id"),
     "display_name" text, "headline" text, "company" text, "company_url" text, "avatar_url" text,
     "sources" jsonb DEFAULT '[]'::jsonb NOT NULL,
     "confirmed_at" timestamp with time zone,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL,
     "updated_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `CREATE TABLE IF NOT EXISTS "commitments" (
     "id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
     "user_id" uuid NOT NULL REFERENCES "public"."users"("id"),
     "title" text NOT NULL, "counterpart" text, "due" text, "outcome" text NOT NULL,
     "source_quote" text, "source_kind" text DEFAULT 'text' NOT NULL, "source_summary" text, "source_transcript" text,
     "status" "commitment_status" DEFAULT 'detected' NOT NULL,
     "scope_start" integer, "scope_end" integer,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL,
     "updated_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `CREATE TABLE IF NOT EXISTS "commitment_nodes" (
     "id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
     "commitment_id" uuid NOT NULL REFERENCES "public"."commitments"("id"),
     "position" integer NOT NULL, "title" text NOT NULL, "kind" text NOT NULL,
     "risky" boolean DEFAULT false NOT NULL, "question" text,
     "status" text DEFAULT 'pending' NOT NULL,
     "artifact" text, "evidence" text, "evidence_kind" text, "evidence_at" timestamp with time zone,
     "updated_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `CREATE TABLE IF NOT EXISTS "feedback_events" (
     "id" bigserial PRIMARY KEY NOT NULL,
     "at" timestamp with time zone DEFAULT now() NOT NULL,
     "user_id" uuid NOT NULL REFERENCES "public"."users"("id"),
     "commitment_id" uuid REFERENCES "public"."commitments"("id"),
     "node_id" uuid REFERENCES "public"."commitment_nodes"("id"),
     "rail" text NOT NULL, "value" text NOT NULL, "note" text
   );`,
  // ARCA for Teams desktop onboarding: "role / team" line.
  `ALTER TABLE "profiles" ADD COLUMN IF NOT EXISTS "role" text;`,
  // ARCA for Teams company board: a commitment shared with an organization.
  `ALTER TABLE "commitments" ADD COLUMN IF NOT EXISTS "organization_id" uuid REFERENCES "public"."organizations"("id");`,
  `ALTER TABLE "commitments" ADD COLUMN IF NOT EXISTS "assignee_id" uuid REFERENCES "public"."users"("id");`,
  `ALTER TABLE "commitments" ADD COLUMN IF NOT EXISTS "source_ref" text;`,
  // ARCA for Teams org membership: admin + invite code.
  `ALTER TABLE "organizations" ADD COLUMN IF NOT EXISTS "admin_user_id" uuid;`,
  `ALTER TABLE "organizations" ADD COLUMN IF NOT EXISTS "join_code" text;`,
  `CREATE UNIQUE INDEX IF NOT EXISTS "organizations_join_code_key" ON "organizations" ("join_code");`,
  // ARCA for Teams ↔ Slack (customer in-house app + per-user tokens).
  `CREATE TABLE IF NOT EXISTS "slack_apps" (
     "organization_id" uuid PRIMARY KEY NOT NULL REFERENCES "public"."organizations"("id"),
     "client_id" text NOT NULL, "client_secret" text NOT NULL,
     "team_id" text, "team_name" text,
     "created_by" uuid REFERENCES "public"."users"("id"),
     "created_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `CREATE TABLE IF NOT EXISTS "slack_connections" (
     "user_id" uuid PRIMARY KEY NOT NULL REFERENCES "public"."users"("id"),
     "organization_id" uuid NOT NULL REFERENCES "public"."organizations"("id"),
     "team_id" text NOT NULL, "team_name" text, "slack_user_id" text NOT NULL,
     "access_token" text NOT NULL, "scope" text,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "signing_secret" text;`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "team_domain" text;`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "bot_token" text;`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "bot_user_id" text;`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "bot_joined_at" timestamp with time zone;`,
  `ALTER TABLE "slack_apps" ADD COLUMN IF NOT EXISTS "distributed" boolean DEFAULT false NOT NULL;`,
  `CREATE TABLE IF NOT EXISTS "slack_conversations" (
     "organization_id" uuid NOT NULL REFERENCES "public"."organizations"("id"), "channel_id" text NOT NULL,
     "name" text, "kind" text NOT NULL, "history_cursor" text, "history_done" boolean DEFAULT false NOT NULL, "error" text,
     "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
     PRIMARY KEY ("organization_id","channel_id"));`,
  `CREATE TABLE IF NOT EXISTS "slack_conversation_access" (
     "organization_id" uuid NOT NULL, "channel_id" text NOT NULL, "user_id" uuid NOT NULL REFERENCES "public"."users"("id"),
     PRIMARY KEY ("organization_id","channel_id","user_id"));`,
  `CREATE TABLE IF NOT EXISTS "slack_messages" (
     "organization_id" uuid NOT NULL, "channel_id" text NOT NULL, "ts" text NOT NULL, "thread_ts" text,
     "slack_user_id" text, "text" text NOT NULL, "reply_count" integer DEFAULT 0 NOT NULL,
     "replies_done" boolean DEFAULT true NOT NULL, "at" timestamp with time zone NOT NULL,
     PRIMARY KEY ("organization_id","channel_id","ts"));`,
  `CREATE INDEX IF NOT EXISTS "slack_messages_org_at_idx" ON "slack_messages" ("organization_id","at");`,
  `CREATE TABLE IF NOT EXISTS "slack_users" (
     "organization_id" uuid NOT NULL, "slack_user_id" text NOT NULL, "name" text NOT NULL,
     PRIMARY KEY ("organization_id","slack_user_id"));`,
  `CREATE TABLE IF NOT EXISTS "slack_backfills" (
     "user_id" uuid PRIMARY KEY NOT NULL REFERENCES "public"."users"("id"), "organization_id" uuid NOT NULL,
     "status" text DEFAULT 'queued' NOT NULL, "users_cursor" text, "users_done" boolean DEFAULT false NOT NULL,
     "list_cursor" text, "list_done" boolean DEFAULT false NOT NULL,
     "messages_imported" integer DEFAULT 0 NOT NULL, "api_calls" integer DEFAULT 0 NOT NULL, "rate_limit_hits" integer DEFAULT 0 NOT NULL,
     "last_error" text, "retry_after" timestamp with time zone, "lease_until" timestamp with time zone,
     "started_at" timestamp with time zone DEFAULT now() NOT NULL, "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
     "finished_at" timestamp with time zone);`,
  `CREATE TABLE IF NOT EXISTS "slack_registration_links" (
     "token_hash" text PRIMARY KEY NOT NULL, "kind" text NOT NULL,
     "organization_id" uuid REFERENCES "public"."organizations"("id"), "created_by" uuid REFERENCES "public"."users"("id"),
     "expires_at" timestamp with time zone NOT NULL, "used_at" timestamp with time zone,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL);`,
  `CREATE TABLE IF NOT EXISTS "slack_global_app" (
     "id" text PRIMARY KEY NOT NULL, "client_id" text NOT NULL, "client_secret" text NOT NULL, "signing_secret" text NOT NULL,
     "updated_at" timestamp with time zone DEFAULT now() NOT NULL);`,
  `ALTER TABLE "slack_conversations" ADD COLUMN IF NOT EXISTS "bot_readable" boolean DEFAULT false NOT NULL;`,
  `CREATE TABLE IF NOT EXISTS "slack_bot_backfills" (
     "organization_id" uuid PRIMARY KEY NOT NULL REFERENCES "public"."organizations"("id"),
     "status" text DEFAULT 'queued' NOT NULL, "users_cursor" text, "users_done" boolean DEFAULT false NOT NULL,
     "list_cursor" text, "list_done" boolean DEFAULT false NOT NULL,
     "messages_imported" integer DEFAULT 0 NOT NULL, "api_calls" integer DEFAULT 0 NOT NULL, "rate_limit_hits" integer DEFAULT 0 NOT NULL,
     "last_error" text, "retry_after" timestamp with time zone, "lease_until" timestamp with time zone,
     "started_at" timestamp with time zone DEFAULT now() NOT NULL, "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
     "finished_at" timestamp with time zone);`,
  // ARCA for Teams desktop recordings.
  `CREATE TABLE IF NOT EXISTS "meetings" (
     "id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
     "user_id" uuid NOT NULL REFERENCES "public"."users"("id"),
     "organization_id" uuid REFERENCES "public"."organizations"("id"),
     "title" text NOT NULL, "summary" text NOT NULL,
     "action_items" jsonb DEFAULT '[]'::jsonb NOT NULL,
     "transcript" text NOT NULL, "duration_sec" integer, "provider" text,
     "started_at" timestamp with time zone NOT NULL,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL
   );`,
  `CREATE INDEX IF NOT EXISTS "meetings_user_started_idx" ON "meetings" USING btree ("user_id","started_at");`,
  `CREATE INDEX IF NOT EXISTS "commitments_org_created_idx" ON "commitments" USING btree ("organization_id","created_at");`,
  `CREATE INDEX IF NOT EXISTS "commitments_user_created_idx" ON "commitments" USING btree ("user_id","created_at");`,
  `CREATE INDEX IF NOT EXISTS "commitment_nodes_commitment_idx" ON "commitment_nodes" USING btree ("commitment_id","position");`,
  `CREATE INDEX IF NOT EXISTS "feedback_events_user_at_idx" ON "feedback_events" USING btree ("user_id","at");`,
];

export function ensureCommitmentSchema(): Promise<void> {
  if (ready) return ready;
  ready = (async () => {
    const database = db();
    if (!database) return;
    for (const statement of STATEMENTS) {
      try {
        await database.execute(sql.raw(statement));
      } catch (err) {
        // Concurrent cold starts can race on CREATE; "already exists" is fine.
        const message = err instanceof Error ? err.message : String(err);
        if (!/already exists|duplicate/i.test(message)) {
          ready = null;
          throw err;
        }
      }
    }
  })();
  return ready;
}
