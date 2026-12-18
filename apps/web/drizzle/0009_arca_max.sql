-- Arca Max M1. Hand-written (numbered 0009: 0008 is taken by 0008_people). Not in the drizzle journal:
-- the 0008 snapshot lags main's schema, so drizzle-kit generate would also emit unrelated tables.
-- Apply with psql. Only adds max_* objects.
CREATE TABLE IF NOT EXISTS max_projects (
  id text PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id),
  name text NOT NULL, aliases jsonb NOT NULL DEFAULT '[]', summary text NOT NULL DEFAULT '',
  created_at timestamptz NOT NULL DEFAULT now());
CREATE TABLE IF NOT EXISTS max_events (
  id bigserial PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id), project_id text,
  kind text NOT NULL, actor text NOT NULL, payload jsonb NOT NULL, refs jsonb NOT NULL DEFAULT '[]',
  client_id text, created_at timestamptz NOT NULL DEFAULT now());
CREATE INDEX IF NOT EXISTS max_events_user_id_idx ON max_events (user_id, id);
CREATE UNIQUE INDEX IF NOT EXISTS max_events_client_uq ON max_events (user_id, client_id) WHERE client_id IS NOT NULL;
CREATE TABLE IF NOT EXISTS max_runners (
  id text PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id),
  caps jsonb NOT NULL DEFAULT '[]', last_seen timestamptz NOT NULL DEFAULT now());
-- Append-only (spec N5): corrections are new events.
CREATE OR REPLACE FUNCTION max_events_append_only() RETURNS trigger AS $$
BEGIN RAISE EXCEPTION 'max_events is append-only'; END; $$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS max_events_no_update ON max_events;
CREATE TRIGGER max_events_no_update BEFORE UPDATE OR DELETE ON max_events
  FOR EACH ROW EXECUTE FUNCTION max_events_append_only();
ALTER TABLE max_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE max_projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE max_runners ENABLE ROW LEVEL SECURITY;
-- No policies: only the server role (which bypasses RLS) can read or write. Clients never talk to the DB directly.
