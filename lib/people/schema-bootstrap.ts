/**
 * Idempotent bootstrap for the people tables (docs/ARCA-PEOPLE.md §4).
 * Migrations in this repo are applied by hand and production's DATABASE_URL
 * is not reachable from a dev machine, so — like
 * lib/commitments/schema-bootstrap.ts — the first people request in each
 * runtime creates what is missing. GENERATED from drizzle/0008_people.sql by
 * scripts/people-bootstrap.py; regenerate rather than edit by hand, so the
 * two never drift.
 */

import { sql } from "drizzle-orm";

import { ensureCommitmentSchema } from "@/lib/commitments/schema-bootstrap";
import { db } from "@/lib/db/client";

export const PEOPLE_SCHEMA_STATEMENTS: readonly string[] = [
  `CREATE TABLE IF NOT EXISTS "connect_handles" (
	"owner" text NOT NULL,
	"handle" text NOT NULL,
	"relay_owner_id" text NOT NULL,
	"linked_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "connect_handles_owner_relay_owner_id_pk" PRIMARY KEY("owner","relay_owner_id")
);`,
  `CREATE TABLE IF NOT EXISTS "encounters" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"owner" text NOT NULL,
	"person_id" uuid NOT NULL,
	"at" timestamp with time zone NOT NULL,
	"place" text,
	"place_label" text,
	"lat" double precision,
	"lng" double precision,
	"via" text NOT NULL,
	"source" text NOT NULL,
	"source_ref" text,
	"recording_consent" boolean,
	"note" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);`,
  `CREATE TABLE IF NOT EXISTS "memory_entry_people" (
	"entry_id" uuid NOT NULL,
	"person_id" uuid NOT NULL,
	CONSTRAINT "memory_entry_people_entry_id_person_id_pk" PRIMARY KEY("entry_id","person_id")
);`,
  `CREATE TABLE IF NOT EXISTS "people" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"owner" text NOT NULL,
	"slug" text NOT NULL,
	"name" text NOT NULL,
	"company" text,
	"role" text,
	"bio" text,
	"emails" text[] DEFAULT '{}'::text[] NOT NULL,
	"phones" text[] DEFAULT '{}'::text[] NOT NULL,
	"links" text[] DEFAULT '{}'::text[] NOT NULL,
	"socials" jsonb,
	"photo_url" text,
	"avatar" integer,
	"recording_consent" boolean,
	"first_met_at" timestamp with time zone,
	"last_met_at" timestamp with time zone,
	"encounter_count" integer DEFAULT 0 NOT NULL,
	"merged_into" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);`,
  `CREATE TABLE IF NOT EXISTS "person_identities" (
	"owner" text NOT NULL,
	"kind" text NOT NULL,
	"value" text NOT NULL,
	"person_id" uuid NOT NULL,
	CONSTRAINT "person_identities_owner_kind_value_pk" PRIMARY KEY("owner","kind","value")
);`,
  `ALTER TABLE "commitments" ADD COLUMN IF NOT EXISTS "person_id" uuid;`,
  `ALTER TABLE "memory_pages" ADD COLUMN IF NOT EXISTS "person_id" uuid;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'encounters_person_id_people_id_fk') THEN
    ALTER TABLE "encounters" ADD CONSTRAINT "encounters_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'memory_entry_people_entry_id_memory_entries_id_fk') THEN
    ALTER TABLE "memory_entry_people" ADD CONSTRAINT "memory_entry_people_entry_id_memory_entries_id_fk" FOREIGN KEY ("entry_id") REFERENCES "public"."memory_entries"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'memory_entry_people_person_id_people_id_fk') THEN
    ALTER TABLE "memory_entry_people" ADD CONSTRAINT "memory_entry_people_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'people_merged_into_people_id_fk') THEN
    ALTER TABLE "people" ADD CONSTRAINT "people_merged_into_people_id_fk" FOREIGN KEY ("merged_into") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'person_identities_person_id_people_id_fk') THEN
    ALTER TABLE "person_identities" ADD CONSTRAINT "person_identities_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `CREATE INDEX IF NOT EXISTS "encounters_owner_person_at_idx" ON "encounters" USING btree ("owner","person_id","at");`,
  `CREATE UNIQUE INDEX IF NOT EXISTS "encounters_dedupe_uniq" ON "encounters" USING btree ("owner","person_id","source","source_ref") WHERE "encounters"."source_ref" is not null;`,
  `CREATE INDEX IF NOT EXISTS "memory_entry_people_person_idx" ON "memory_entry_people" USING btree ("person_id");`,
  `CREATE UNIQUE INDEX IF NOT EXISTS "people_owner_slug_live_uniq" ON "people" USING btree ("owner","slug") WHERE "people"."merged_into" is null;`,
  `CREATE INDEX IF NOT EXISTS "people_owner_last_met_idx" ON "people" USING btree ("owner","last_met_at");`,
  `CREATE INDEX IF NOT EXISTS "person_identities_person_idx" ON "person_identities" USING btree ("person_id");`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'commitments_person_id_people_id_fk') THEN
    ALTER TABLE "commitments" ADD CONSTRAINT "commitments_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'memory_pages_person_id_people_id_fk') THEN
    ALTER TABLE "memory_pages" ADD CONSTRAINT "memory_pages_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;
  END IF;
END $$;`,
  `CREATE INDEX IF NOT EXISTS "commitments_user_person_idx" ON "commitments" USING btree ("user_id","person_id");`,
  `CREATE UNIQUE INDEX IF NOT EXISTS "memory_pages_owner_person_uniq" ON "memory_pages" USING btree ("owner","person_id") WHERE "memory_pages"."person_id" is not null;`,
];

let ready: Promise<void> | null = null;

export function ensurePeopleSchema(): Promise<void> {
  if (ready) return ready;
  ready = (async () => {
    const database = db();
    if (!database) return;
    // commitments.person_id is added here, so commitments must exist first.
    // A failure there must not leave this promise rejected for the life of
    // the runtime: reset so the next request retries.
    try {
      await ensureCommitmentSchema();
    } catch (err) {
      ready = null;
      throw err;
    }
    for (const statement of PEOPLE_SCHEMA_STATEMENTS) {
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
