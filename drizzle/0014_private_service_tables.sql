-- Apply after 0010. Newly created tables are private to the server role.
CREATE TABLE IF NOT EXISTS "arca_now" (
  "owner" text PRIMARY KEY NOT NULL,
  "card" jsonb NOT NULL,
  "png" bytea,
  "png_type" text,
  "png_updated_at" timestamp with time zone,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE "arca_now" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "cloud_enrollments" ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON TABLE "arca_now", "cloud_enrollments" FROM PUBLIC;
