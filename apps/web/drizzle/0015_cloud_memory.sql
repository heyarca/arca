-- Apply manually after 0014. Only the server role may access these tables.
CREATE TABLE memory_keys (
  owner text PRIMARY KEY,
  epoch uuid NOT NULL,
  writer text NOT NULL,
  wrapped_key text NOT NULL,
  last_wake_at timestamptz,
  change bigint NOT NULL DEFAULT 0,
  updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE memory_records (
  owner text NOT NULL REFERENCES memory_keys(owner) ON DELETE CASCADE,
  kind text NOT NULL,
  id text NOT NULL,
  revision bigint NOT NULL,
  change bigint NOT NULL,
  wake_at timestamptz,
  notified_wake_at timestamptz,
  body text,
  deleted_at timestamptz,
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (owner, kind, id),
  CHECK ((body IS NULL) = (deleted_at IS NOT NULL))
);
CREATE UNIQUE INDEX memory_records_change_idx ON memory_records (owner, change);
CREATE INDEX memory_records_wake_idx ON memory_records (wake_at) WHERE wake_at IS NOT NULL;

CREATE TABLE memory_answers (
  owner text NOT NULL REFERENCES memory_keys(owner) ON DELETE CASCADE,
  id text NOT NULL,
  body text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (owner, id)
);

-- Exports can also read legacy memory before the account enables sync.
CREATE TABLE memory_reads (
  owner text NOT NULL,
  at timestamptz NOT NULL DEFAULT clock_timestamp(),
  who text NOT NULL,
  why text NOT NULL,
  count integer NOT NULL
);
CREATE INDEX memory_reads_owner_at_idx ON memory_reads (owner, at);

ALTER TABLE memory_keys ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_records ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_answers ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_reads ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON TABLE memory_keys, memory_records, memory_answers, memory_reads FROM PUBLIC;
