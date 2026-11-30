//! SQLite schema for one Brain collection, versioned with `user_version`.
//!
//! Tables and constraints follow the DDL in
//! `docs/architecture/v3/MEMORY-ENGINE.md`, in the order the CRM store needs
//! them: 1 commits, 2 events + revocations, 3 entities, 4 aliases,
//! 5 redirects, 6 event entities, 7 claims, 8 promises, 9 relationship
//! signals, 10 gesture receipts, plus the derived FTS5 search index. Times
//! are UTC epoch milliseconds, intervals are start-inclusive and
//! end-exclusive, and `seq` values only compare within the same collection.
//!
//! Version 1 is the initial shipped shape, so `SCHEMA` creates it directly
//! the same way the Harness store does; later versions add idempotent
//! migration steps keyed by target version.

/// The schema version this build of the store creates and understands.
pub(crate) const SCHEMA_VERSION: i64 = 1;

pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS commits (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  recorded_at INTEGER NOT NULL,
  device_id TEXT NOT NULL,
  command_id TEXT NOT NULL,
  request_hash TEXT NOT NULL,
  UNIQUE(device_id, command_id)
) STRICT;

CREATE TABLE IF NOT EXISTS events (
  id TEXT PRIMARY KEY,
  channel TEXT NOT NULL CHECK(channel IN (
    'recording','telegram','slack','imessage','email','browser',
    'calendar','meeting','user','t3','legacy'
  )),
  source_account TEXT NOT NULL,
  source_object TEXT NOT NULL,
  source_revision TEXT NOT NULL,
  segment_key TEXT NOT NULL,
  thread_key TEXT,
  occurred_at INTEGER NOT NULL,
  recorded_seq INTEGER NOT NULL REFERENCES commits(seq),
  trust TEXT NOT NULL CHECK(trust IN ('verified','direct','external','derived')),
  source_ref TEXT NOT NULL CHECK(json_valid(source_ref)),
  content_hash TEXT NOT NULL,
  UNIQUE(channel, source_account, source_object, source_revision, segment_key)
) STRICT;
CREATE INDEX IF NOT EXISTS events_by_thread ON events(thread_key, occurred_at);

CREATE TABLE IF NOT EXISTS event_revocations (
  event_id TEXT PRIMARY KEY REFERENCES events(id),
  revoked_seq INTEGER NOT NULL REFERENCES commits(seq)
) STRICT;

CREATE TABLE IF NOT EXISTS entities (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('person','org','project','topic')),
  display_name TEXT NOT NULL,
  created_seq INTEGER NOT NULL REFERENCES commits(seq)
) STRICT;

CREATE TABLE IF NOT EXISTS entity_aliases (
  id TEXT PRIMARY KEY,
  entity_id TEXT NOT NULL REFERENCES entities(id),
  kind TEXT NOT NULL CHECK(kind IN ('name','email','phone','handle','speaker')),
  namespace TEXT NOT NULL,
  lookup_key TEXT NOT NULL,
  verified INTEGER NOT NULL CHECK(verified IN (0,1)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to IS NULL OR valid_to > valid_from),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  CHECK(verified = 0 OR kind IN ('email','phone','handle'))
) STRICT;
CREATE INDEX IF NOT EXISTS aliases_lookup
  ON entity_aliases(kind, namespace, lookup_key, valid_to);
CREATE UNIQUE INDEX IF NOT EXISTS verified_identity_active
  ON entity_aliases(kind, namespace, lookup_key)
  WHERE verified = 1 AND valid_to IS NULL;

CREATE TABLE IF NOT EXISTS entity_redirects (
  from_id TEXT NOT NULL REFERENCES entities(id),
  to_id TEXT NOT NULL REFERENCES entities(id),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  PRIMARY KEY(from_id, recorded_from),
  CHECK(from_id <> to_id),
  CHECK(recorded_to IS NULL OR recorded_to > recorded_from)
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS redirect_open
  ON entity_redirects(from_id) WHERE recorded_to IS NULL;

CREATE TABLE IF NOT EXISTS event_entities (
  event_id TEXT NOT NULL REFERENCES events(id),
  entity_id TEXT NOT NULL REFERENCES entities(id),
  role TEXT NOT NULL CHECK(role IN ('speaker','sender','recipient','attendee','mentioned')),
  PRIMARY KEY(event_id, entity_id, role)
) STRICT;
CREATE INDEX IF NOT EXISTS entity_events ON event_entities(entity_id, event_id);

CREATE TABLE IF NOT EXISTS claims (
  id TEXT PRIMARY KEY,
  slot_key TEXT NOT NULL,
  subject_id TEXT NOT NULL REFERENCES entities(id),
  predicate TEXT NOT NULL CHECK(predicate IN (
    'role','affiliation','contact_preference','contract_term',
    'works_at','works_on','knows','introduced_by','related_to'
  )),
  object_entity_id TEXT REFERENCES entities(id),
  value_json TEXT CHECK(value_json IS NULL OR json_valid(value_json)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to IS NULL OR valid_to > valid_from),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  superseded_by TEXT REFERENCES claims(id),
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0.0 AND 1.0),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  CHECK((object_entity_id IS NULL) <> (value_json IS NULL)),
  CHECK((object_entity_id IS NOT NULL) = (predicate IN (
    'works_at','works_on','knows','introduced_by','related_to'
  ))),
  CHECK(recorded_to IS NULL OR recorded_to > recorded_from),
  CHECK(superseded_by IS NULL OR (superseded_by <> id AND recorded_to IS NOT NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS claims_by_slot
  ON claims(slot_key, recorded_to, valid_from, valid_to);
CREATE INDEX IF NOT EXISTS edge_from
  ON claims(subject_id, predicate, recorded_to, valid_from);
CREATE INDEX IF NOT EXISTS edge_to
  ON claims(object_entity_id, predicate, recorded_to, valid_from);

CREATE TABLE IF NOT EXISTS promises (
  id TEXT PRIMARY KEY,
  creditor_id TEXT NOT NULL REFERENCES entities(id),
  debtor_id TEXT NOT NULL REFERENCES entities(id),
  description TEXT NOT NULL CHECK(length(trim(description)) > 0),
  due_date INTEGER,
  status TEXT NOT NULL CHECK(status IN ('pending','done','canceled','expired')),
  evidence_event_id TEXT REFERENCES events(id),
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  CHECK(creditor_id <> debtor_id)
) STRICT;
CREATE INDEX IF NOT EXISTS promises_by_creditor ON promises(creditor_id, status);
CREATE INDEX IF NOT EXISTS promises_by_debtor ON promises(debtor_id, status);

CREATE TABLE IF NOT EXISTS relationship_signals (
  id TEXT PRIMARY KEY,
  viewer_id TEXT NOT NULL REFERENCES entities(id),
  person_id TEXT NOT NULL REFERENCES entities(id),
  direction TEXT NOT NULL CHECK(direction IN ('give','take')),
  weight INTEGER NOT NULL CHECK(weight BETWEEN 1 AND 3),
  occurred_at INTEGER NOT NULL,
  source_ref TEXT NOT NULL CHECK(json_valid(source_ref)),
  CHECK(viewer_id <> person_id)
) STRICT;
CREATE INDEX IF NOT EXISTS signals_recent
  ON relationship_signals(viewer_id, person_id, occurred_at);

CREATE TABLE IF NOT EXISTS gesture_receipts (
  gesture_id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  collection_id TEXT NOT NULL,
  origin TEXT NOT NULL,
  command_id TEXT NOT NULL,
  request_hash TEXT NOT NULL,
  target_ref TEXT NOT NULL,
  action TEXT NOT NULL,
  mapping_version INTEGER NOT NULL,
  state TEXT NOT NULL,
  memory_ref TEXT,
  run_id TEXT,
  UNIQUE(user_id, origin, command_id)
) STRICT;

CREATE VIRTUAL TABLE IF NOT EXISTS entity_fts USING fts5(body, entity_id UNINDEXED);
CREATE VIRTUAL TABLE IF NOT EXISTS claim_fts USING fts5(body, claim_id UNINDEXED);
"#;
