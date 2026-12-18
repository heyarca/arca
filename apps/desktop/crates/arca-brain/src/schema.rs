//! SQLite schema for one Brain collection, versioned with `user_version`.
//!
//! Version 4 widens the promise status with `discarded`: a desktop to-do the
//! owner retires without a done or broken verdict. SQLite cannot alter a
//! CHECK constraint, so `MIGRATION_V4` rebuilds `promise_history` in place
//! with every row it had.
//!
//! Version 3 widens the registered claim predicates with `decision`,
//! `note`, and `preference`: the value-bearing claims the desktop Memory
//! screen and the highlight gestures write. SQLite cannot alter a CHECK
//! constraint, so `MIGRATION_V3` rebuilds `claims` in place with every row,
//! index, and view it had.
//!
//! Version 2 is the memory engine DDL of
//! `docs/architecture/v3/MEMORY-ENGINE.md` (claims with `claim_evidence`,
//! the `promise_history` ledger, the document-shaped relationship signals,
//! the `search_docs`/`search_fts` pair, and the `facts`/`edges`/
//! `current_promises` views) plus the Relationship OS records
//! (`gesture_receipts`, the Brain-side `gesture_marks` projection) and the
//! commit-adjacent stores the engine names (connector cursors, the
//! extraction queue, review candidates, device deltas, execution requests).
//! One documented addition beyond the docs: `claims.provenance`, recording
//! whether the user, the AI, or a confirmed source asserted the fact.
//!
//! Times are UTC epoch milliseconds, intervals are start-inclusive and
//! end-exclusive, and `seq` values only compare within the same collection.
//!
//! `SCHEMA` creates the current shape directly; databases created by an
//! earlier shipped version walk the idempotent migration steps below, each
//! in one transaction together with its version stamp. Version 1 (the first
//! shipped shape) is migrated by `MIGRATION_V2`, which adds the provenance
//! column, builds `claim_evidence` from the existing source references,
//! rebuilds promises and signals onto the document shapes with a synthetic
//! legacy-import event as their source, and creates the new index, tables,
//! and views. `search_vec` is intentionally absent from both: the vector
//! table exists only after sqlite-vec is loaded, exactly as the doc
//! prescribes.

/// The schema version this build of the store creates and understands.
pub(crate) const SCHEMA_VERSION: i64 = 4;
/// The lowest schema version that migrates forward to [`SCHEMA_VERSION`].
pub(crate) const OLDEST_MIGRATABLE_VERSION: i64 = 1;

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
    'works_at','works_on','knows','introduced_by','related_to',
    'decision','note','preference'
  )),
  object_entity_id TEXT REFERENCES entities(id),
  value_json TEXT CHECK(value_json IS NULL OR json_valid(value_json)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to IS NULL OR valid_to > valid_from),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  superseded_by TEXT REFERENCES claims(id) DEFERRABLE INITIALLY DEFERRED,
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0.0 AND 1.0),
  provenance TEXT NOT NULL DEFAULT 'user'
    CHECK(provenance IN ('ai','user','verified')),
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
CREATE INDEX IF NOT EXISTS claims_subject_provenance
  ON claims(subject_id, provenance, recorded_to);

CREATE TABLE IF NOT EXISTS claim_evidence (
  claim_id TEXT NOT NULL REFERENCES claims(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  polarity TEXT NOT NULL CHECK(polarity IN ('supports','contradicts')),
  recorded_seq INTEGER NOT NULL REFERENCES commits(seq),
  extractor_version TEXT NOT NULL,
  PRIMARY KEY(claim_id, event_id, source_span)
) STRICT;
CREATE INDEX IF NOT EXISTS evidence_by_event ON claim_evidence(event_id);

CREATE VIEW IF NOT EXISTS facts AS
  SELECT * FROM claims WHERE object_entity_id IS NULL;
CREATE VIEW IF NOT EXISTS edges AS
  SELECT * FROM claims WHERE object_entity_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS promises (
  id TEXT PRIMARY KEY,
  commitment_key TEXT NOT NULL UNIQUE,
  promisor_id TEXT NOT NULL REFERENCES entities(id),
  beneficiary_id TEXT NOT NULL REFERENCES entities(id),
  action TEXT NOT NULL CHECK(length(trim(action)) > 0),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  CHECK(promisor_id <> beneficiary_id)
) STRICT;
CREATE INDEX IF NOT EXISTS promises_by_beneficiary ON promises(beneficiary_id);
CREATE INDEX IF NOT EXISTS promises_by_promisor ON promises(promisor_id);

CREATE TABLE IF NOT EXISTS promise_history (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  seq INTEGER NOT NULL REFERENCES commits(seq),
  status TEXT NOT NULL CHECK(status IN ('open','done','broken','snoozed','discarded')),
  due_at INTEGER,
  due_local_date TEXT,
  due_timezone TEXT,
  snooze_until INTEGER,
  evidence_event_id TEXT REFERENCES events(id),
  PRIMARY KEY(promise_id, seq),
  CHECK(due_at IS NULL OR due_local_date IS NULL),
  CHECK((due_at IS NOT NULL OR due_local_date IS NOT NULL) = (due_timezone IS NOT NULL)),
  CHECK((status = 'snoozed') = (snooze_until IS NOT NULL)),
  CHECK(status NOT IN ('done','broken') OR evidence_event_id IS NOT NULL)
) STRICT;

CREATE VIEW IF NOT EXISTS current_promises AS
SELECT p.id, p.commitment_key, p.promisor_id, p.beneficiary_id, p.action,
       p.source_event_id, p.source_span,
       h.seq, h.status, h.due_at, h.due_local_date, h.due_timezone,
       h.snooze_until, h.evidence_event_id
FROM promises p JOIN promise_history h ON h.promise_id = p.id
WHERE h.seq = (SELECT max(x.seq) FROM promise_history x WHERE x.promise_id = p.id);

CREATE TABLE IF NOT EXISTS relationship_signals (
  viewer_id TEXT NOT NULL REFERENCES entities(id),
  person_id TEXT NOT NULL REFERENCES entities(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  kind TEXT NOT NULL CHECK(kind IN ('direct_contact','reply','give','take')),
  occurred_at INTEGER NOT NULL,
  reply_to_event_id TEXT REFERENCES events(id),
  reply_ms INTEGER CHECK(reply_ms >= 0),
  weight INTEGER CHECK(weight BETWEEN 1 AND 3),
  PRIMARY KEY(viewer_id, person_id, kind, event_id),
  CHECK(viewer_id <> person_id),
  CHECK((kind = 'reply') = (reply_to_event_id IS NOT NULL)),
  CHECK((kind = 'reply') = (reply_ms IS NOT NULL)),
  CHECK((kind IN ('give','take')) = (weight IS NOT NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS signals_recent
  ON relationship_signals(viewer_id, person_id, occurred_at);

CREATE TABLE IF NOT EXISTS search_docs (
  id INTEGER PRIMARY KEY,
  event_id TEXT NOT NULL REFERENCES events(id),
  span_key TEXT NOT NULL,
  normalized_text TEXT NOT NULL,
  UNIQUE(event_id, span_key)
) STRICT;
CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(normalized_text, tokenize='trigram');

CREATE TABLE IF NOT EXISTS connector_cursors (
  connector TEXT NOT NULL,
  source_account TEXT NOT NULL,
  cursor TEXT NOT NULL CHECK(json_valid(cursor)),
  updated_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(connector, source_account)
) STRICT;

CREATE TABLE IF NOT EXISTS extraction_queue (
  source_event_id TEXT NOT NULL REFERENCES events(id),
  extractor_version TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('queued','running','done','failed')),
  attempts INTEGER NOT NULL DEFAULT 0,
  updated_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(source_event_id, extractor_version)
) STRICT;

CREATE TABLE IF NOT EXISTS review_candidates (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  target_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  resolved_seq INTEGER REFERENCES commits(seq)
) STRICT;

CREATE TABLE IF NOT EXISTS device_deltas (
  seq INTEGER NOT NULL REFERENCES commits(seq),
  ordinal INTEGER NOT NULL,
  payload TEXT NOT NULL CHECK(json_valid(payload)),
  PRIMARY KEY(seq, ordinal)
) STRICT;

CREATE TABLE IF NOT EXISTS execution_requests (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  revision INTEGER NOT NULL,
  action_hash TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('requested','accepted','consumed','canceled')),
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(promise_id, revision, action_hash)
) STRICT;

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

CREATE TABLE IF NOT EXISTS gesture_marks (
  id TEXT PRIMARY KEY,
  gesture_id TEXT NOT NULL REFERENCES gesture_receipts(gesture_id),
  user_id TEXT NOT NULL,
  collection_id TEXT NOT NULL,
  action_family TEXT NOT NULL,
  canonical_target TEXT NOT NULL,
  event_id TEXT NOT NULL REFERENCES events(id),
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  UNIQUE(user_id, collection_id, canonical_target, action_family)
) STRICT;

CREATE VIRTUAL TABLE IF NOT EXISTS entity_fts USING fts5(body, entity_id UNINDEXED);
CREATE VIRTUAL TABLE IF NOT EXISTS claim_fts USING fts5(body, claim_id UNINDEXED);
"#;

/// Version 1 to version 2, in one transaction with the version stamp.
/// `{NOW_MS}` and `{LEGACY_EVENT}` are replaced at run time: the synthetic
/// commit and legacy event that migrated promises and signals cite as their
/// source. Rows keep every value they carried in version 1.
pub(crate) const MIGRATION_V2: &str = r#"
ALTER TABLE claims ADD COLUMN provenance TEXT NOT NULL DEFAULT 'user'
  CHECK(provenance IN ('ai','user','verified'));
CREATE INDEX IF NOT EXISTS claims_subject_provenance
  ON claims(subject_id, provenance, recorded_to);

INSERT INTO commits (recorded_at, device_id, command_id, request_hash)
  VALUES ({NOW_MS}, 'schema-migration', 'legacy-import-v2', 'legacy-import-v2');
INSERT INTO events (
    id, channel, source_account, source_object, source_revision, segment_key,
    occurred_at, recorded_seq, trust, source_ref, content_hash)
  VALUES ('{LEGACY_EVENT}', 'legacy', 'schema-migration', 'schema-v2', '1', 'legacy-import',
          {NOW_MS}, (SELECT max(seq) FROM commits), 'derived', '{}', 'legacy-import');

CREATE TABLE claim_evidence (
  claim_id TEXT NOT NULL REFERENCES claims(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  polarity TEXT NOT NULL CHECK(polarity IN ('supports','contradicts')),
  recorded_seq INTEGER NOT NULL REFERENCES commits(seq),
  extractor_version TEXT NOT NULL,
  PRIMARY KEY(claim_id, event_id, source_span)
) STRICT;
CREATE INDEX IF NOT EXISTS evidence_by_event ON claim_evidence(event_id);
INSERT INTO claim_evidence (claim_id, event_id, source_span, polarity, recorded_seq, extractor_version)
  SELECT id, source_event_id, '{"kind":"record"}', 'supports', recorded_from, 'schema-v2-backfill'
  FROM claims;

ALTER TABLE promises RENAME TO promises_v1;
CREATE TABLE promises (
  id TEXT PRIMARY KEY,
  commitment_key TEXT NOT NULL UNIQUE,
  promisor_id TEXT NOT NULL REFERENCES entities(id),
  beneficiary_id TEXT NOT NULL REFERENCES entities(id),
  action TEXT NOT NULL CHECK(length(trim(action)) > 0),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  CHECK(promisor_id <> beneficiary_id)
) STRICT;
CREATE INDEX IF NOT EXISTS promises_by_beneficiary ON promises(beneficiary_id);
CREATE INDEX IF NOT EXISTS promises_by_promisor ON promises(promisor_id);
INSERT INTO promises (id, commitment_key, promisor_id, beneficiary_id, action, source_event_id, source_span)
  SELECT id, 'legacy:' || id, debtor_id, creditor_id, description,
         COALESCE(evidence_event_id, '{LEGACY_EVENT}'), '{"kind":"record"}'
  FROM promises_v1;

CREATE TABLE promise_history (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  seq INTEGER NOT NULL REFERENCES commits(seq),
  status TEXT NOT NULL CHECK(status IN ('open','done','broken','snoozed')),
  due_at INTEGER,
  due_local_date TEXT,
  due_timezone TEXT,
  snooze_until INTEGER,
  evidence_event_id TEXT REFERENCES events(id),
  PRIMARY KEY(promise_id, seq),
  CHECK(due_at IS NULL OR due_local_date IS NULL),
  CHECK((due_at IS NOT NULL OR due_local_date IS NOT NULL) = (due_timezone IS NOT NULL)),
  CHECK((status = 'snoozed') = (snooze_until IS NOT NULL)),
  CHECK(status NOT IN ('done','broken') OR evidence_event_id IS NOT NULL)
) STRICT;
INSERT INTO promise_history (promise_id, seq, status, due_at, due_local_date, due_timezone, snooze_until, evidence_event_id)
  SELECT id, (SELECT max(seq) FROM commits),
         CASE status WHEN 'done' THEN 'done' ELSE 'open' END,
         due_date, NULL, CASE WHEN due_date IS NOT NULL THEN 'UTC' END,
         NULL, evidence_event_id
  FROM promises_v1;
DROP TABLE promises_v1;

CREATE VIEW IF NOT EXISTS current_promises AS
SELECT p.id, p.commitment_key, p.promisor_id, p.beneficiary_id, p.action,
       p.source_event_id, p.source_span,
       h.seq, h.status, h.due_at, h.due_local_date, h.due_timezone,
       h.snooze_until, h.evidence_event_id
FROM promises p JOIN promise_history h ON h.promise_id = p.id
WHERE h.seq = (SELECT max(x.seq) FROM promise_history x WHERE x.promise_id = p.id);

ALTER TABLE relationship_signals RENAME TO relationship_signals_v1;
CREATE TABLE relationship_signals (
  viewer_id TEXT NOT NULL REFERENCES entities(id),
  person_id TEXT NOT NULL REFERENCES entities(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  kind TEXT NOT NULL CHECK(kind IN ('direct_contact','reply','give','take')),
  occurred_at INTEGER NOT NULL,
  reply_to_event_id TEXT REFERENCES events(id),
  reply_ms INTEGER CHECK(reply_ms >= 0),
  weight INTEGER CHECK(weight BETWEEN 1 AND 3),
  PRIMARY KEY(viewer_id, person_id, kind, event_id),
  CHECK(viewer_id <> person_id),
  CHECK((kind = 'reply') = (reply_to_event_id IS NOT NULL)),
  CHECK((kind = 'reply') = (reply_ms IS NOT NULL)),
  CHECK((kind IN ('give','take')) = (weight IS NOT NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS signals_recent
  ON relationship_signals(viewer_id, person_id, occurred_at);
INSERT OR IGNORE INTO relationship_signals
    (viewer_id, person_id, event_id, kind, occurred_at, reply_to_event_id, reply_ms, weight)
  SELECT viewer_id, person_id, '{LEGACY_EVENT}', direction, occurred_at, NULL, NULL, weight
  FROM relationship_signals_v1;
DROP TABLE relationship_signals_v1;

CREATE TABLE IF NOT EXISTS search_docs (
  id INTEGER PRIMARY KEY,
  event_id TEXT NOT NULL REFERENCES events(id),
  span_key TEXT NOT NULL,
  normalized_text TEXT NOT NULL,
  UNIQUE(event_id, span_key)
) STRICT;
CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(normalized_text, tokenize='trigram');

CREATE VIEW IF NOT EXISTS facts AS SELECT * FROM claims WHERE object_entity_id IS NULL;
CREATE VIEW IF NOT EXISTS edges AS SELECT * FROM claims WHERE object_entity_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS connector_cursors (
  connector TEXT NOT NULL,
  source_account TEXT NOT NULL,
  cursor TEXT NOT NULL CHECK(json_valid(cursor)),
  updated_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(connector, source_account)
) STRICT;
CREATE TABLE IF NOT EXISTS extraction_queue (
  source_event_id TEXT NOT NULL REFERENCES events(id),
  extractor_version TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('queued','running','done','failed')),
  attempts INTEGER NOT NULL DEFAULT 0,
  updated_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(source_event_id, extractor_version)
) STRICT;
CREATE TABLE IF NOT EXISTS review_candidates (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  target_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  resolved_seq INTEGER REFERENCES commits(seq)
) STRICT;
CREATE TABLE IF NOT EXISTS device_deltas (
  seq INTEGER NOT NULL REFERENCES commits(seq),
  ordinal INTEGER NOT NULL,
  payload TEXT NOT NULL CHECK(json_valid(payload)),
  PRIMARY KEY(seq, ordinal)
) STRICT;
CREATE TABLE IF NOT EXISTS execution_requests (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  revision INTEGER NOT NULL,
  action_hash TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('requested','accepted','consumed','canceled')),
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(promise_id, revision, action_hash)
) STRICT;
CREATE TABLE IF NOT EXISTS gesture_marks (
  id TEXT PRIMARY KEY,
  gesture_id TEXT NOT NULL REFERENCES gesture_receipts(gesture_id),
  user_id TEXT NOT NULL,
  collection_id TEXT NOT NULL,
  action_family TEXT NOT NULL,
  canonical_target TEXT NOT NULL,
  event_id TEXT NOT NULL REFERENCES events(id),
  created_seq INTEGER NOT NULL REFERENCES commits(seq),
  UNIQUE(user_id, collection_id, canonical_target, action_family)
) STRICT;
"#;

/// Id of the synthetic legacy event migrated version 1 promises and signals
/// cite as their source.
pub(crate) const LEGACY_IMPORT_EVENT_ID: &str = "schema-v2-legacy-import";

/// Version 2 to version 3: rebuild `claims` with the widened predicate CHECK.
/// Runs with foreign keys off (the documented SQLite table-rebuild steps),
/// inside one transaction with the version stamp; the caller re-enables
/// foreign keys and runs `foreign_key_check` before committing.
pub(crate) const MIGRATION_V3: &str = r#"
DROP VIEW IF EXISTS facts;
DROP VIEW IF EXISTS edges;
CREATE TABLE claims_v3 (
  id TEXT PRIMARY KEY,
  slot_key TEXT NOT NULL,
  subject_id TEXT NOT NULL REFERENCES entities(id),
  predicate TEXT NOT NULL CHECK(predicate IN (
    'role','affiliation','contact_preference','contract_term',
    'works_at','works_on','knows','introduced_by','related_to',
    'decision','note','preference'
  )),
  object_entity_id TEXT REFERENCES entities(id),
  value_json TEXT CHECK(value_json IS NULL OR json_valid(value_json)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to IS NULL OR valid_to > valid_from),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  superseded_by TEXT REFERENCES claims(id) DEFERRABLE INITIALLY DEFERRED,
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0.0 AND 1.0),
  provenance TEXT NOT NULL DEFAULT 'user'
    CHECK(provenance IN ('ai','user','verified')),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  CHECK((object_entity_id IS NULL) <> (value_json IS NULL)),
  CHECK((object_entity_id IS NOT NULL) = (predicate IN (
    'works_at','works_on','knows','introduced_by','related_to'
  ))),
  CHECK(recorded_to IS NULL OR recorded_to > recorded_from),
  CHECK(superseded_by IS NULL OR (superseded_by <> id AND recorded_to IS NOT NULL))
) STRICT;
INSERT INTO claims_v3 (id, slot_key, subject_id, predicate, object_entity_id, value_json,
    valid_from, valid_to, recorded_from, recorded_to, superseded_by, confidence, provenance,
    source_event_id)
  SELECT id, slot_key, subject_id, predicate, object_entity_id, value_json,
    valid_from, valid_to, recorded_from, recorded_to, superseded_by, confidence, provenance,
    source_event_id
  FROM claims;
DROP TABLE claims;
ALTER TABLE claims_v3 RENAME TO claims;
CREATE INDEX IF NOT EXISTS claims_by_slot
  ON claims(slot_key, recorded_to, valid_from, valid_to);
CREATE INDEX IF NOT EXISTS edge_from
  ON claims(subject_id, predicate, recorded_to, valid_from);
CREATE INDEX IF NOT EXISTS edge_to
  ON claims(object_entity_id, predicate, recorded_to, valid_from);
CREATE INDEX IF NOT EXISTS claims_subject_provenance
  ON claims(subject_id, provenance, recorded_to);
CREATE VIEW IF NOT EXISTS facts AS SELECT * FROM claims WHERE object_entity_id IS NULL;
CREATE VIEW IF NOT EXISTS edges AS SELECT * FROM claims WHERE object_entity_id IS NOT NULL;
"#;

/// Widen the promise status with `discarded`. The rows move verbatim; only
/// the status CHECK changes. The `current_promises` view goes with the table
/// (a dropped table leaves a view the schema cannot parse) and comes back
/// with its exact documented text.
pub(crate) const MIGRATION_V4: &str = r#"
DROP VIEW IF EXISTS current_promises;
CREATE TABLE promise_history_v4 (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  seq INTEGER NOT NULL REFERENCES commits(seq),
  status TEXT NOT NULL CHECK(status IN ('open','done','broken','snoozed','discarded')),
  due_at INTEGER,
  due_local_date TEXT,
  due_timezone TEXT,
  snooze_until INTEGER,
  evidence_event_id TEXT REFERENCES events(id),
  PRIMARY KEY(promise_id, seq),
  CHECK(due_at IS NULL OR due_local_date IS NULL),
  CHECK((due_at IS NOT NULL OR due_local_date IS NOT NULL) = (due_timezone IS NOT NULL)),
  CHECK((status = 'snoozed') = (snooze_until IS NOT NULL)),
  CHECK(status NOT IN ('done','broken') OR evidence_event_id IS NOT NULL)
) STRICT;
INSERT INTO promise_history_v4 (promise_id, seq, status, due_at, due_local_date, due_timezone,
    snooze_until, evidence_event_id)
  SELECT promise_id, seq, status, due_at, due_local_date, due_timezone, snooze_until,
    evidence_event_id
  FROM promise_history;
DROP TABLE promise_history;
ALTER TABLE promise_history_v4 RENAME TO promise_history;
CREATE VIEW IF NOT EXISTS current_promises AS
SELECT p.id, p.commitment_key, p.promisor_id, p.beneficiary_id, p.action,
       p.source_event_id, p.source_span,
       h.seq, h.status, h.due_at, h.due_local_date, h.due_timezone,
       h.snooze_until, h.evidence_event_id
FROM promises p JOIN promise_history h ON h.promise_id = p.id
WHERE h.seq = (SELECT max(x.seq) FROM promise_history x WHERE x.promise_id = p.id);
"#;
