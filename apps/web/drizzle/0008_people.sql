CREATE TABLE "connect_handles" (
	"owner" text NOT NULL,
	"handle" text NOT NULL,
	"relay_owner_id" text NOT NULL,
	"linked_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "connect_handles_owner_relay_owner_id_pk" PRIMARY KEY("owner","relay_owner_id")
);
--> statement-breakpoint
CREATE TABLE "encounters" (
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
);
--> statement-breakpoint
CREATE TABLE "memory_entry_people" (
	"entry_id" uuid NOT NULL,
	"person_id" uuid NOT NULL,
	CONSTRAINT "memory_entry_people_entry_id_person_id_pk" PRIMARY KEY("entry_id","person_id")
);
--> statement-breakpoint
CREATE TABLE "people" (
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
);
--> statement-breakpoint
CREATE TABLE "person_identities" (
	"owner" text NOT NULL,
	"kind" text NOT NULL,
	"value" text NOT NULL,
	"person_id" uuid NOT NULL,
	CONSTRAINT "person_identities_owner_kind_value_pk" PRIMARY KEY("owner","kind","value")
);
--> statement-breakpoint
ALTER TABLE "commitments" ADD COLUMN "person_id" uuid;--> statement-breakpoint
ALTER TABLE "memory_pages" ADD COLUMN "person_id" uuid;--> statement-breakpoint
ALTER TABLE "encounters" ADD CONSTRAINT "encounters_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "memory_entry_people" ADD CONSTRAINT "memory_entry_people_entry_id_memory_entries_id_fk" FOREIGN KEY ("entry_id") REFERENCES "public"."memory_entries"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "memory_entry_people" ADD CONSTRAINT "memory_entry_people_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "people" ADD CONSTRAINT "people_merged_into_people_id_fk" FOREIGN KEY ("merged_into") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "person_identities" ADD CONSTRAINT "person_identities_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "encounters_owner_person_at_idx" ON "encounters" USING btree ("owner","person_id","at");--> statement-breakpoint
CREATE UNIQUE INDEX "encounters_dedupe_uniq" ON "encounters" USING btree ("owner","person_id","source","source_ref") WHERE "encounters"."source_ref" is not null;--> statement-breakpoint
CREATE INDEX "memory_entry_people_person_idx" ON "memory_entry_people" USING btree ("person_id");--> statement-breakpoint
CREATE UNIQUE INDEX "people_owner_slug_live_uniq" ON "people" USING btree ("owner","slug") WHERE "people"."merged_into" is null;--> statement-breakpoint
CREATE INDEX "people_owner_last_met_idx" ON "people" USING btree ("owner","last_met_at");--> statement-breakpoint
CREATE INDEX "person_identities_person_idx" ON "person_identities" USING btree ("person_id");--> statement-breakpoint
ALTER TABLE "commitments" ADD CONSTRAINT "commitments_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "memory_pages" ADD CONSTRAINT "memory_pages_person_id_people_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "commitments_user_person_idx" ON "commitments" USING btree ("user_id","person_id");--> statement-breakpoint
CREATE UNIQUE INDEX "memory_pages_owner_person_uniq" ON "memory_pages" USING btree ("owner","person_id") WHERE "memory_pages"."person_id" is not null;