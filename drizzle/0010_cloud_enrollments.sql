-- Free-tier enrollment gate. Hand-written like 0009 (not in the drizzle journal).
-- The app creates it on first enroll (lib/arca/enrollments.ts); psql is optional.
CREATE TABLE IF NOT EXISTS "cloud_enrollments" (
  "device_id" text PRIMARY KEY NOT NULL,
  "ip_hash" text,
  "platform" text,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  "last_enrolled_at" timestamp with time zone DEFAULT now() NOT NULL,
  "enroll_count" integer DEFAULT 1 NOT NULL
);
CREATE INDEX IF NOT EXISTS "cloud_enrollments_ip_created_idx" ON "cloud_enrollments" USING btree ("ip_hash","created_at");
CREATE INDEX IF NOT EXISTS "cloud_enrollments_created_idx" ON "cloud_enrollments" USING btree ("created_at");
