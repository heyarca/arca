//! Integration tests for the Brain store. In-memory SQLite, a migrated
//! version 1 fixture, and synthetic data only.

use arca_brain::{
    AliasKind, BrainStore, ChangeEvent, Citation, ClaimCorrection, ClaimEvidenceInput,
    ClaimPredicate, Commit, ContactHeat, DueSpec, EMBEDDING_DIMENSION, Entity, EntityKind, Event,
    EventChannel, EventRole, EventTrust, EvidencePolarity, GestureInput, GestureMarkInput,
    NewAlias, NewClaim, NewEvent, NewPromise, NewSearchDoc, Promise, PromiseState, PromiseStatus,
    Provenance, RelationshipTemperature, SearchResults, SignalInput, SignalKind, SourceSpan,
    rrf_fuse,
};
use serde_json::json;

/// Fixed synthetic epoch: 2023-11-14T22:13:20Z.
const BASE: i64 = 1_700_000_000_000;

/// The version 1 schema as committed (1323d88d), kept verbatim so the
/// migration runs against the real shipped shape.
const SCHEMA_V1: &str = r#"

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

fn store() -> BrainStore {
    BrainStore::open_in_memory().unwrap()
}

fn commit(tag: &str) -> Commit {
    Commit::new("test-device", format!("cmd-{tag}"), format!("hash-{tag}"))
}

fn person(s: &BrainStore, tag: &str, name: &str) -> Entity {
    s.create_entity(&commit(tag), EntityKind::Person, name)
        .unwrap()
        .value
}

fn event(s: &BrainStore, tag: &str, occurred_at: i64) -> Event {
    s.record_event(
        &commit(tag),
        NewEvent {
            channel: EventChannel::Meeting,
            source_account: "acct".to_string(),
            source_object: format!("obj-{tag}"),
            source_revision: "1".to_string(),
            segment_key: format!("seg-{tag}"),
            thread_key: Some(format!("thread-{tag}")),
            occurred_at,
            trust: EventTrust::Direct,
            source_ref: json!({ "kind": "test", "tag": tag }),
            content_hash: format!("content-{tag}"),
        },
    )
    .unwrap()
    .value
}

fn evidence(event_id: &str) -> ClaimEvidenceInput {
    ClaimEvidenceInput {
        event_id: event_id.to_string(),
        span: SourceSpan::Record,
        polarity: EvidencePolarity::Supports,
        extractor_version: "test-extractor-1".to_string(),
    }
}

#[allow(clippy::too_many_arguments)] // helper over a synthetic corpus
fn fact_claim(
    s: &BrainStore,
    tag: &str,
    subject: &str,
    slot: &str,
    predicate: ClaimPredicate,
    value: serde_json::Value,
    valid_from: i64,
    source_event_id: &str,
) -> arca_brain::Claim {
    s.add_claim(
        &commit(tag),
        subject,
        NewClaim {
            slot_key: slot.to_string(),
            predicate,
            object_entity_id: None,
            value: Some(value),
            valid_from: Some(valid_from),
            confidence: 0.9,
            provenance: Provenance::User,
            source_event_id: source_event_id.to_string(),
            evidence: vec![evidence(source_event_id)],
        },
    )
    .unwrap()
    .value
}

fn open_promise(
    s: &BrainStore,
    tag: &str,
    promisor: &str,
    beneficiary: &str,
    action: &str,
    source_event: &str,
    due: Option<DueSpec>,
) -> Promise {
    s.add_promise(
        &commit(tag),
        NewPromise {
            commitment_key: format!("key-{tag}"),
            promisor_id: promisor.to_string(),
            beneficiary_id: beneficiary.to_string(),
            action: action.to_string(),
            source_event_id: source_event.to_string(),
            source_span: SourceSpan::Record,
            due,
        },
        None,
    )
    .unwrap()
    .value
}

fn owner_of_the_world(s: &BrainStore) -> String {
    person(s, "p-2", "Owner").id
}

#[test]
fn entity_alias_claim_dossier_roundtrip() {
    let s = store();
    let acme = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Acme Corp")
        .unwrap()
        .value;
    let jane = person(&s, "p-1", "Jane Doe");
    let owner_id = owner_of_the_world(&s);

    let meeting = event(&s, "ev-1", BASE);
    s.link_event_entity(
        &commit("link-1"),
        &meeting.id,
        &jane.id,
        EventRole::Attendee,
    )
    .unwrap();

    let alias = s
        .add_alias(
            &commit("al-1"),
            &jane.id,
            NewAlias {
                kind: AliasKind::Email,
                namespace: "gmail".to_string(),
                lookup_key: "jane@example.test".to_string(),
                verified: true,
                valid_from: BASE,
                valid_to: None,
            },
            &meeting.id,
        )
        .unwrap();
    assert!(!alias.existed);

    let role = fact_claim(
        &s,
        "cl-1",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("CTO"),
        BASE,
        &meeting.id,
    );
    let works_at = s
        .add_claim(
            &commit("cl-2"),
            &jane.id,
            NewClaim {
                slot_key: format!("jane.works_at.{}", acme.id),
                predicate: ClaimPredicate::WorksAt,
                object_entity_id: Some(acme.id.clone()),
                value: None,
                valid_from: Some(BASE),
                confidence: 1.0,
                provenance: Provenance::Ai,
                source_event_id: meeting.id.clone(),
                evidence: vec![evidence(&meeting.id)],
            },
        )
        .unwrap()
        .value;

    let promise = open_promise(
        &s,
        "pr-1",
        &jane.id,
        &owner_id,
        "Send the proposal",
        &meeting.id,
        Some(DueSpec::At(BASE + 3 * 86_400_000)),
    );

    s.add_signal(SignalInput {
        viewer_id: owner_id.clone(),
        person_id: jane.id.clone(),
        kind: SignalKind::Give,
        event_id: meeting.id.clone(),
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: Some(2),
    })
    .unwrap();

    let dossier = s.get_dossier_as_of(&jane.id, BASE + 86_400_000).unwrap();
    assert_eq!(dossier.entity, jane);
    assert_eq!(dossier.facts.len(), 2);
    assert_eq!(dossier.facts[0].slot_key, "jane.role");
    assert_eq!(dossier.facts[0].value, Some(json!("CTO")));
    assert_eq!(dossier.facts[0].provenance, Provenance::User);
    assert_eq!(dossier.facts[1].predicate, ClaimPredicate::WorksAt);
    assert_eq!(
        dossier.facts[1].provenance,
        Provenance::Ai,
        "AI facts arrive badged"
    );
    assert_eq!(dossier.open_promises_as_promisor, vec![promise]);
    assert!(dossier.open_promises_as_beneficiary.is_empty());
    assert_eq!(dossier.recent_signals.len(), 1);
    assert_eq!(dossier.recent_signals[0].kind, SignalKind::Give);
    assert_eq!(dossier.recent_events.len(), 1);
    assert_eq!(dossier.recent_events[0].event.id, meeting.id);
    assert_eq!(dossier.recent_events[0].roles, vec![EventRole::Attendee]);
    assert_eq!(role.recorded_to, None);
    assert_eq!(works_at.valid_to, None);

    let people = s.list_people().unwrap();
    assert_eq!(
        people
            .iter()
            .map(|p| p.display_name.as_str())
            .collect::<Vec<_>>(),
        vec!["Jane Doe", "Owner"]
    );
}

#[test]
fn bitemporal_supersede_preserves_history() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let e1 = event(&s, "ev-1", BASE);
    let e2 = event(&s, "ev-2", BASE + 86_400_000);

    let a = fact_claim(
        &s,
        "cl-1",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("Engineer"),
        BASE,
        &e1.id,
    );
    let known_before = a.recorded_from;

    let t2 = BASE + 10 * 86_400_000;
    let b = s
        .supersede_claim(
            &commit("cl-2"),
            &a.id,
            ClaimCorrection {
                object_entity_id: None,
                value: Some(json!("VP Engineering")),
                valid_from: Some(t2),
                confidence: 1.0,
                provenance: Provenance::User,
                source_event_id: e2.id.clone(),
                evidence: vec![evidence(&e2.id)],
            },
        )
        .unwrap();
    assert!(!b.existed);
    let known_after = b.value.recorded_from;
    assert!(known_after > known_before);

    let history = s.claims_for_subject(&jane.id, None).unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].id, a.id);
    assert_eq!(
        history[0].valid_to, None,
        "the original row keeps its as-known validity"
    );
    assert_eq!(history[0].recorded_to, Some(known_after));
    let correction_id = history[0].superseded_by.clone().unwrap();
    assert_eq!(
        history[1].id, correction_id,
        "the correction copy preserves the old value"
    );
    assert_eq!(history[1].value, Some(json!("Engineer")));
    assert_eq!(history[1].valid_from, BASE);
    assert_eq!(history[1].valid_to, Some(t2));
    assert_eq!(history[1].recorded_from, known_after);
    assert_eq!(history[2].id, b.value.id);
    assert_eq!(history[2].valid_from, t2);

    let before = s
        .claims_as_of(&jane.id, BASE + 86_400_000, known_before)
        .unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].value, Some(json!("Engineer")));

    let mid = s
        .claims_as_of(&jane.id, BASE + 86_400_000, known_after)
        .unwrap();
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].value, Some(json!("Engineer")));
    assert_eq!(mid[0].valid_to, Some(t2));

    let after = s
        .claims_as_of(&jane.id, t2 + 86_400_000, known_after)
        .unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].value, Some(json!("VP Engineering")));

    let old_belief = s
        .claims_as_of(&jane.id, t2 + 86_400_000, known_before)
        .unwrap();
    assert_eq!(old_belief.len(), 1);
    assert_eq!(old_belief[0].value, Some(json!("Engineer")));

    // The correction copy inherits the old claim's evidence rows.
    let copy_evidence = s.claim_evidence(&correction_id).unwrap();
    assert_eq!(copy_evidence.len(), 1);
    assert_eq!(copy_evidence[0].event_id, e1.id);
}

#[test]
fn add_claim_supersedes_a_conflicting_slot() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let e1 = event(&s, "ev-1", BASE);

    let first = fact_claim(
        &s,
        "cl-1",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("Engineer"),
        BASE,
        &e1.id,
    );

    let again = s
        .add_claim(
            &commit("cl-2"),
            &jane.id,
            NewClaim {
                slot_key: "jane.role".to_string(),
                predicate: ClaimPredicate::Role,
                object_entity_id: None,
                value: Some(json!("Engineer")),
                valid_from: Some(BASE),
                confidence: 0.9,
                provenance: Provenance::User,
                source_event_id: e1.id.clone(),
                evidence: vec![evidence(&e1.id)],
            },
        )
        .unwrap();
    assert!(again.existed);
    assert_eq!(again.value.id, first.id);

    let second = fact_claim(
        &s,
        "cl-3",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("CTO"),
        BASE,
        &e1.id,
    );
    let closed = s.claims_for_subject(&jane.id, None).unwrap();
    assert_eq!(closed.len(), 2);
    assert_eq!(
        closed[0].id, first.id,
        "history keeps the superseded generation"
    );
    assert_eq!(closed[0].recorded_to, Some(second.recorded_from));
    assert_eq!(closed[0].superseded_by, Some(second.id.clone()));
    assert_eq!(closed[1].id, second.id);
    let current = s
        .claims_as_of(&jane.id, BASE + 86_400_000, second.recorded_from)
        .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].value, Some(json!("CTO")));

    let t3 = BASE + 30 * 86_400_000;
    let third = fact_claim(
        &s,
        "cl-4",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("Advisor"),
        t3,
        &e1.id,
    );
    let history = s.claims_for_subject(&jane.id, None).unwrap();
    assert_eq!(history.len(), 4); // first, second, correction of second, third
    let correction = history
        .iter()
        .find(|c| c.valid_to == Some(t3))
        .expect("correction copy");
    assert_eq!(correction.value, Some(json!("CTO")));
    let mid = s
        .claims_as_of(&jane.id, BASE + 86_400_000, third.recorded_from)
        .unwrap();
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].value, Some(json!("CTO")));
    let late = s
        .claims_as_of(&jane.id, t3 + 86_400_000, third.recorded_from)
        .unwrap();
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].value, Some(json!("Advisor")));
}

#[test]
fn claim_evidence_multisource_and_revocation_reevaluation() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let e1 = event(&s, "ev-1", BASE);
    let e2 = event(&s, "ev-2", BASE);

    let claim = s
        .add_claim(
            &commit("cl-1"),
            &jane.id,
            NewClaim {
                slot_key: "jane.contract".to_string(),
                predicate: ClaimPredicate::ContractTerm,
                object_entity_id: None,
                value: Some(json!({ "term": "pilot", "discount": "20%" })),
                valid_from: Some(BASE),
                confidence: 0.9,
                provenance: Provenance::Ai,
                source_event_id: e1.id.clone(),
                evidence: vec![evidence(&e1.id), evidence(&e2.id)],
            },
        )
        .unwrap()
        .value;

    let rows = s.claim_evidence(&claim.id).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.polarity == EvidencePolarity::Supports)
    );

    let known = s.current_seq().unwrap();
    assert!(s.claim_is_visible(&claim.id, known).unwrap());
    assert_eq!(s.claims_as_of(&jane.id, BASE, known).unwrap().len(), 1);
    assert_eq!(s.get_dossier_as_of(&jane.id, BASE).unwrap().facts.len(), 1);

    // Revoke one of two sources: the claim survives on the other citation.
    s.revoke_event(&commit("rv-1"), &e1.id).unwrap();
    let known = s.current_seq().unwrap();
    assert!(s.claim_is_visible(&claim.id, known).unwrap());
    assert_eq!(s.claims_as_of(&jane.id, BASE, known).unwrap().len(), 1);
    assert_eq!(s.get_dossier_as_of(&jane.id, BASE).unwrap().facts.len(), 1);

    // A contradicting citation does not keep a claim alive, but it is stored.
    let e3 = event(&s, "ev-3", BASE);
    let attached = s
        .attach_claim_evidence(
            &commit("ce-1"),
            &claim.id,
            ClaimEvidenceInput {
                event_id: e3.id.clone(),
                span: SourceSpan::Text {
                    start_byte: 0,
                    end_byte: 5,
                },
                polarity: EvidencePolarity::Contradicts,
                extractor_version: "test-extractor-1".to_string(),
            },
        )
        .unwrap();
    assert!(!attached.existed);
    assert_eq!(s.claim_evidence(&claim.id).unwrap().len(), 3);

    // Revoke the last surviving support: the claim disappears from every read.
    s.revoke_event(&commit("rv-2"), &e2.id).unwrap();
    let known = s.current_seq().unwrap();
    assert!(!s.claim_is_visible(&claim.id, known).unwrap());
    assert!(s.claims_as_of(&jane.id, BASE, known).unwrap().is_empty());
    assert!(
        s.get_dossier_as_of(&jane.id, BASE)
            .unwrap()
            .facts
            .is_empty()
    );

    // Re-attaching the identical citation replays; flipping polarity on the
    // same span conflicts.
    let replay = s
        .attach_claim_evidence(
            &commit("ce-2"),
            &claim.id,
            ClaimEvidenceInput {
                event_id: e3.id.clone(),
                span: SourceSpan::Text {
                    start_byte: 0,
                    end_byte: 5,
                },
                polarity: EvidencePolarity::Contradicts,
                extractor_version: "test-extractor-1".to_string(),
            },
        )
        .unwrap();
    assert!(replay.existed);
    let conflict = s.attach_claim_evidence(
        &commit("ce-3"),
        &claim.id,
        ClaimEvidenceInput {
            event_id: e3.id.clone(),
            span: SourceSpan::Text {
                start_byte: 0,
                end_byte: 5,
            },
            polarity: EvidencePolarity::Supports,
            extractor_version: "test-extractor-1".to_string(),
        },
    );
    assert!(conflict.is_err());
}

#[test]
fn promise_lifecycle_and_optimistic_concurrency() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let jane = person(&s, "p-2", "Jane Doe");
    let meeting = event(&s, "ev-1", BASE);
    let evidence_event = event(&s, "ev-2", BASE);
    let day = 86_400_000;

    let promise = open_promise(
        &s,
        "pr-1",
        &jane.id,
        &owner.id,
        "Send the proposal",
        &meeting.id,
        Some(DueSpec::At(BASE + 3 * day)),
    );
    assert_eq!(promise.status, PromiseStatus::Open);
    assert_eq!(promise.due_at, Some(BASE + 3 * day));

    // Stale views conflict with both sequences carried, per the command API.
    let stale = s.set_promise_state(
        &commit("pr-2"),
        &promise.id,
        promise.seq - 1,
        PromiseState::Open,
    );
    match stale {
        Err(arca_brain::BrainError::VersionConflict {
            expected_seq,
            current_seq,
        }) => {
            assert_eq!(expected_seq, promise.seq - 1);
            assert_eq!(current_seq, promise.seq);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }

    // Snooze, then wake, then close on evidence.
    let snoozed = s
        .set_promise_state(
            &commit("pr-3"),
            &promise.id,
            promise.seq,
            PromiseState::Snoozed { until: BASE + day },
        )
        .unwrap()
        .value;
    assert_eq!(snoozed.status, PromiseStatus::Snoozed);
    assert_eq!(snoozed.snooze_until, Some(BASE + day));
    assert_eq!(snoozed.due_at, Some(BASE + 3 * day), "due carried forward");

    let awake = s
        .set_promise_state(
            &commit("pr-4"),
            &promise.id,
            snoozed.seq,
            PromiseState::Open,
        )
        .unwrap()
        .value;
    assert_eq!(awake.status, PromiseStatus::Open);

    // done without a real evidence event is rejected.
    let no_evidence = s.set_promise_state(
        &commit("pr-5"),
        &promise.id,
        awake.seq,
        PromiseState::Done {
            evidence: Citation {
                event_id: String::new(),
                span: SourceSpan::Record,
            },
        },
    );
    assert!(no_evidence.is_err());
    let unknown_evidence = s.set_promise_state(
        &commit("pr-6"),
        &promise.id,
        awake.seq,
        PromiseState::Done {
            evidence: Citation {
                event_id: "no-such-event".to_string(),
                span: SourceSpan::Record,
            },
        },
    );
    assert!(unknown_evidence.is_err());

    let done = s
        .set_promise_state(
            &commit("pr-7"),
            &promise.id,
            awake.seq,
            PromiseState::Done {
                evidence: Citation {
                    event_id: evidence_event.id.clone(),
                    span: SourceSpan::Record,
                },
            },
        )
        .unwrap()
        .value;
    assert_eq!(done.status, PromiseStatus::Done);
    assert_eq!(done.evidence_event_id, Some(evidence_event.id.clone()));

    // done is a verdict: no further transitions.
    let terminal = s.set_promise_state(&commit("pr-8"), &promise.id, done.seq, PromiseState::Open);
    assert!(terminal.is_err());

    let history = s.promise_history(&promise.id).unwrap();
    assert_eq!(history.len(), 4);
    assert_eq!(history[0].status, PromiseStatus::Open);
    assert_eq!(history[1].status, PromiseStatus::Snoozed);
    assert_eq!(history[2].status, PromiseStatus::Open);
    assert_eq!(history[3].status, PromiseStatus::Done);
    assert_eq!(
        history[3].evidence_event_id,
        Some(evidence_event.id.clone())
    );

    // The commitment key deduplicates re-extractions of the same promise.
    let duplicate = s
        .add_promise(
            &commit("pr-9"),
            NewPromise {
                commitment_key: "key-pr-1".to_string(),
                promisor_id: jane.id.clone(),
                beneficiary_id: owner.id.clone(),
                action: "Send the proposal".to_string(),
                source_event_id: meeting.id.clone(),
                source_span: SourceSpan::Record,
                due: None,
            },
            None,
        )
        .unwrap();
    assert!(duplicate.existed);
    assert_eq!(duplicate.value.id, promise.id);

    // Deadline edits are transitions that keep the status.
    let second = open_promise(
        &s,
        "pr-10",
        &owner.id,
        &jane.id,
        "Review the draft",
        &meeting.id,
        None,
    );
    assert_eq!(second.due_at, None);
    let redued = s
        .set_promise_due(
            &commit("pr-11"),
            &second.id,
            second.seq,
            Some(DueSpec::LocalDate {
                date: "2026-12-04".to_string(),
                timezone: "Asia/Seoul".to_string(),
            }),
        )
        .unwrap()
        .value;
    assert_eq!(redued.status, PromiseStatus::Open);
    assert_eq!(redued.due_local_date, Some("2026-12-04".to_string()));
    assert_eq!(redued.due_timezone, Some("Asia/Seoul".to_string()));

    let ledger = s.list_promises(None).unwrap();
    assert_eq!(ledger.len(), 2, "closed promises stay on the ledger");
    assert_eq!(
        ledger[0].status,
        PromiseStatus::Open,
        "open rows sort first"
    );

    let owned = s.list_promises(Some(&owner.id)).unwrap();
    assert_eq!(
        owned.len(),
        2,
        "owner is promisor of one and beneficiary of the other"
    );

    let dossier = s.get_dossier(&owner.id).unwrap();
    assert_eq!(dossier.open_promises_as_promisor.len(), 1);
    assert_eq!(dossier.open_promises_as_promisor[0].id, second.id);
    assert_eq!(
        dossier.open_promises_as_beneficiary.len(),
        0,
        "done promises leave the open sections"
    );
}

/// A promise owed to the keeper with a local-calendar day, the quick-add shape.
fn typed_todo(s: &BrainStore, tag: &str, owner: &str, keeper: &str, due: &str) -> Promise {
    s.add_promise(
        &commit(tag),
        NewPromise {
            commitment_key: format!("key-{tag}"),
            promisor_id: owner.to_string(),
            beneficiary_id: keeper.to_string(),
            action: "Call the bank".to_string(),
            source_event_id: event(s, &format!("ev-{tag}"), BASE).id,
            source_span: SourceSpan::Record,
            due: Some(DueSpec::LocalDate {
                date: due.to_string(),
                timezone: "Asia/Seoul".to_string(),
            }),
        },
        None,
    )
    .unwrap()
    .value
}

#[test]
fn an_open_promise_is_discarded_without_a_verdict_and_stays_retired() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let keeper = s
        .create_entity(&commit("keeper"), EntityKind::Topic, "Arca")
        .unwrap()
        .value;
    let promise = typed_todo(&s, "pr-20", &owner.id, &keeper.id, "2026-12-05");

    let stale = s.discard_promise(&commit("pr-21"), &promise.id, promise.seq - 1);
    assert!(matches!(
        stale,
        Err(arca_brain::BrainError::VersionConflict { .. })
    ));

    let discarded = s
        .discard_promise(&commit("pr-21"), &promise.id, promise.seq)
        .unwrap();
    assert_eq!(discarded.value.status, PromiseStatus::Discarded);
    assert_eq!(
        discarded.value.due_local_date.as_deref(),
        Some("2026-12-05")
    );
    assert_eq!(discarded.value.evidence_event_id, None);
    // A retry of the same request now carries a stale view, per the ledger contract.
    assert!(matches!(
        s.discard_promise(&commit("pr-21"), &promise.id, promise.seq),
        Err(arca_brain::BrainError::VersionConflict { .. })
    ));

    // No verdict, and nothing moves afterwards.
    let done = s.set_promise_state(
        &commit("pr-22"),
        &promise.id,
        discarded.value.seq,
        PromiseState::Done {
            evidence: Citation {
                event_id: event(&s, "ev-done", BASE).id,
                span: SourceSpan::Record,
            },
        },
    );
    assert!(matches!(
        done,
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    let snooze = s.set_promise_state(
        &commit("pr-23"),
        &promise.id,
        discarded.value.seq,
        PromiseState::Snoozed { until: BASE },
    );
    assert!(matches!(
        snooze,
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    assert!(matches!(
        s.discard_promise(&commit("pr-24"), &promise.id, discarded.value.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    assert!(matches!(
        s.reopen_promise(&commit("pr-25"), &promise.id, discarded.value.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    assert!(matches!(
        s.set_promise_due(&commit("pr-26"), &promise.id, discarded.value.seq, None),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));

    let history = s.promise_history(&promise.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, PromiseStatus::Open);
    assert_eq!(history[1].status, PromiseStatus::Discarded);
    assert_eq!(history[1].due_local_date.as_deref(), Some("2026-12-05"));
    // The index reads only open and snoozed, so the row is out of the active list.
    assert!(s.memory_index().unwrap().promises.is_empty());
    let ledger = s.list_promises(None).unwrap();
    assert_eq!(ledger.len(), 1, "a discarded promise stays on the ledger");
}

#[test]
fn a_corrected_wording_keeps_the_promise_and_leaves_a_closed_one_alone() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let keeper = s
        .create_entity(&commit("keeper"), EntityKind::Topic, "Arca")
        .unwrap()
        .value;
    let promise = typed_todo(&s, "pr-20", &owner.id, &keeper.id, "2026-12-05");
    let first = promise.action.clone();
    // Back and forth: the same wording can return, and every reader of the ledger learns of it.
    for (tag, wording) in [
        ("pr-21", "Send the final quote"),
        ("pr-22", first.as_str()),
        ("pr-26", "Send the final quote"),
    ] {
        let before = s.current_seq().unwrap();
        let saved = s
            .correct_promise_action(&commit(tag), &promise.id, &format!(" {wording} "))
            .unwrap()
            .value;
        assert_eq!(saved.action, wording);
        assert!(s.current_seq().unwrap() > before);
    }
    // An old command that arrives again does not undo what came after it.
    let again = s
        .correct_promise_action(&commit("pr-22"), &promise.id, &first)
        .unwrap()
        .value;
    assert_eq!(again.action, "Send the final quote");
    let rows = s.list_promises(None).unwrap();
    let expected = Promise {
        action: "Send the final quote".into(),
        ..promise.clone()
    };
    assert_eq!(rows, [expected]);
    assert_eq!(s.promise_history(&promise.id).unwrap().len(), 1);
    assert!(matches!(
        s.correct_promise_action(&commit("pr-23"), &promise.id, "  "),
        Err(arca_brain::BrainError::Invalid(_))
    ));
    s.discard_promise(&commit("pr-24"), &promise.id, promise.seq)
        .unwrap();
    assert!(matches!(
        s.correct_promise_action(&commit("pr-25"), &promise.id, "Too late"),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
}

#[test]
fn discard_and_reopen_refuse_settled_promises() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let jane = person(&s, "p-2", "Jane Doe");
    let meeting = event(&s, "ev-1", BASE);
    let evidence = event(&s, "ev-2", BASE);
    let promise = open_promise(
        &s,
        "pr-30",
        &owner.id,
        &jane.id,
        "Send the proposal",
        &meeting.id,
        None,
    );
    let done = s
        .set_promise_state(
            &commit("pr-31"),
            &promise.id,
            promise.seq,
            PromiseState::Done {
                evidence: Citation {
                    event_id: evidence.id.clone(),
                    span: SourceSpan::Record,
                },
            },
        )
        .unwrap()
        .value;
    // A settled verdict keeps its verdict: no discard, and the generic state
    // write stays closed.
    assert!(matches!(
        s.discard_promise(&commit("pr-32"), &promise.id, done.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    assert!(matches!(
        s.set_promise_state(&commit("pr-33"), &promise.id, done.seq, PromiseState::Open),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));

    // A broken verdict refuses both writes the same way.
    let owed = open_promise(
        &s,
        "pr-34",
        &jane.id,
        &owner.id,
        "Return the tools",
        &meeting.id,
        None,
    );
    let broken = s
        .set_promise_state(
            &commit("pr-35"),
            &owed.id,
            owed.seq,
            PromiseState::Broken {
                evidence: Citation {
                    event_id: evidence.id.clone(),
                    span: SourceSpan::Record,
                },
            },
        )
        .unwrap()
        .value;
    assert!(matches!(
        s.reopen_promise(&commit("pr-36"), &owed.id, broken.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    assert!(matches!(
        s.discard_promise(&commit("pr-37"), &owed.id, broken.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
    // Open promises reopen nowhere: reopen is only the undo of a done verdict.
    let second = open_promise(
        &s,
        "pr-37",
        &owner.id,
        &jane.id,
        "Review the draft",
        &meeting.id,
        None,
    );
    assert!(matches!(
        s.reopen_promise(&commit("pr-38"), &second.id, second.seq),
        Err(arca_brain::BrainError::InvalidTransition(_))
    ));
}

#[test]
fn reopen_restores_a_done_promise_with_its_due_and_history() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let keeper = s
        .create_entity(&commit("keeper"), EntityKind::Topic, "Arca")
        .unwrap()
        .value;
    let promise = typed_todo(&s, "pr-40", &owner.id, &keeper.id, "2026-12-05");
    let evidence = event(&s, "ev-done", BASE);
    let done = s
        .set_promise_state(
            &commit("pr-41"),
            &promise.id,
            promise.seq,
            PromiseState::Done {
                evidence: Citation {
                    event_id: evidence.id.clone(),
                    span: SourceSpan::Record,
                },
            },
        )
        .unwrap()
        .value;
    let reopened = s
        .reopen_promise(&commit("pr-42"), &promise.id, done.seq)
        .unwrap()
        .value;
    assert_eq!(reopened.id, promise.id, "the same promise, not a copy");
    assert_eq!(reopened.status, PromiseStatus::Open);
    assert_eq!(reopened.due_local_date.as_deref(), Some("2026-12-05"));
    assert_eq!(reopened.due_timezone.as_deref(), Some("Asia/Seoul"));
    assert_eq!(reopened.evidence_event_id, None);

    let history = s.promise_history(&promise.id).unwrap();
    assert_eq!(
        history.iter().map(|h| h.status).collect::<Vec<_>>(),
        [
            PromiseStatus::Open,
            PromiseStatus::Done,
            PromiseStatus::Open
        ]
    );
    assert_eq!(s.memory_index().unwrap().promises.len(), 1);

    // A second completion is a fresh verdict with its own evidence.
    let evidence2 = event(&s, "ev-done-2", BASE + 1);
    let again = s
        .set_promise_state(
            &commit("pr-43"),
            &promise.id,
            reopened.seq,
            PromiseState::Done {
                evidence: Citation {
                    event_id: evidence2.id.clone(),
                    span: SourceSpan::Record,
                },
            },
        )
        .unwrap()
        .value;
    assert_eq!(again.status, PromiseStatus::Done);
    assert_eq!(again.evidence_event_id, Some(evidence2.id));
    assert_eq!(s.promise_history(&promise.id).unwrap().len(), 4);
}

#[test]
fn reopening_a_done_promise_survives_a_cold_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain.sqlite3");
    let promise_id = {
        let s = BrainStore::open(&path).unwrap();
        let owner = person(&s, "p-1", "Owner");
        let keeper = s
            .create_entity(&commit("keeper"), EntityKind::Topic, "Arca")
            .unwrap()
            .value;
        let promise = typed_todo(&s, "pr-50", &owner.id, &keeper.id, "2026-12-05");
        let evidence = event(&s, "ev-done", BASE);
        let done = s
            .set_promise_state(
                &commit("pr-51"),
                &promise.id,
                promise.seq,
                PromiseState::Done {
                    evidence: Citation {
                        event_id: evidence.id.clone(),
                        span: SourceSpan::Record,
                    },
                },
            )
            .unwrap()
            .value;
        (promise.id, done.seq)
    };
    let (promise_id, done_seq) = promise_id;
    let s = BrainStore::open(&path).unwrap();
    let reopened = s
        .reopen_promise(&commit("pr-52"), &promise_id, done_seq)
        .unwrap()
        .value;
    assert_eq!(reopened.status, PromiseStatus::Open);
    assert_eq!(reopened.due_local_date.as_deref(), Some("2026-12-05"));
    let history = s.promise_history(&promise_id).unwrap();
    assert_eq!(history.len(), 3);
}

#[test]
fn the_v3_schema_migrates_to_v4_and_keeps_every_promise_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain-v3.sqlite3");
    let (promise_id, history_len) = {
        let s = BrainStore::open(&path).unwrap();
        let owner = person(&s, "p-1", "Owner");
        let keeper = s
            .create_entity(&commit("keeper"), EntityKind::Topic, "Arca")
            .unwrap()
            .value;
        let promise = typed_todo(&s, "pr-60", &owner.id, &keeper.id, "2026-12-05");
        let id = promise.id;
        let rows = s.promise_history(&id).unwrap().len();
        (id, rows)
    };
    {
        // Put the file back on the v3 shape: the old status CHECK, stamp 3.
        let conn = rusqlite::Connection::open(&path).unwrap();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'promise_history'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let old = sql.replace(",'discarded'", "");
        assert_ne!(old, sql, "fixture rewrote the status CHECK");
        conn.execute_batch("PRAGMA writable_schema = ON;").unwrap();
        conn.execute(
            "UPDATE sqlite_master SET sql = ?1 WHERE name = 'promise_history'",
            [old],
        )
        .unwrap();
        conn.execute_batch("PRAGMA writable_schema = OFF; PRAGMA user_version = 3;")
            .unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let rejected = conn.execute(
            "UPDATE promise_history SET status = 'discarded' WHERE promise_id = ?1",
            [&promise_id],
        );
        assert!(
            rejected.is_err(),
            "the v3 fixture rejects the discarded status"
        );
    }
    let s = BrainStore::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 4);
    assert_eq!(s.promise_history(&promise_id).unwrap().len(), history_len);
    let owner = person(&s, "p-2", "Owner Again");
    let keeper = s
        .create_entity(&commit("keeper-2"), EntityKind::Topic, "Arca")
        .unwrap()
        .value;
    let todo = typed_todo(&s, "pr-61", &owner.id, &keeper.id, "2026-12-06");
    let discarded = s
        .discard_promise(&commit("pr-62"), &todo.id, todo.seq)
        .unwrap()
        .value;
    assert_eq!(discarded.status, PromiseStatus::Discarded);
    assert!(
        s.memory_index()
            .unwrap()
            .promises
            .iter()
            .all(|p| p.id != todo.id),
        "the discarded row leaves the active index"
    );
}

#[test]
fn fts_search_finds_entities_claims_and_short_aliases() {
    let s = store();
    let beatrice = person(&s, "p-1", "Beatrice Kwon");
    let _org = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Northwind Labs")
        .unwrap();
    let meeting = event(&s, "ev-1", BASE);
    let claim = fact_claim(
        &s,
        "cl-1",
        &beatrice.id,
        "deal.note",
        ClaimPredicate::ContactPreference,
        json!({ "title": "quarterly contract review" }),
        BASE,
        &meeting.id,
    );

    let hits: SearchResults = s.search("Beatrice").unwrap();
    assert_eq!(hits.entities.len(), 1);
    assert_eq!(hits.entities[0].id, beatrice.id);
    assert_eq!(hits.claims.len(), 0);

    let case_folded = s.search("kwon").unwrap();
    assert_eq!(case_folded.entities.len(), 1, "trigram search folds case");

    let value_hits = s.search("contract review").unwrap();
    assert_eq!(value_hits.claims.len(), 1);
    assert_eq!(value_hits.claims[0].id, claim.id);

    // One and two character queries fall back to alias and name prefixes.
    s.add_alias(
        &commit("al-1"),
        &beatrice.id,
        NewAlias {
            kind: AliasKind::Name,
            namespace: "speaker".to_string(),
            lookup_key: "BK".to_string(),
            verified: false,
            valid_from: BASE,
            valid_to: None,
        },
        &meeting.id,
    )
    .unwrap();
    let alias_hits = s.search("BK").unwrap();
    assert_eq!(alias_hits.entities.len(), 1);
    assert_eq!(alias_hits.entities[0].id, beatrice.id);
    let prefix_hits = s.search("Be").unwrap();
    assert_eq!(prefix_hits.entities.len(), 1);

    let empty = s.search("   ").unwrap();
    assert!(empty.entities.is_empty() && empty.claims.is_empty());
}

#[test]
fn search_documents_and_revocation() {
    let s = store();
    let meeting = event(&s, "ev-1", BASE);
    let transcript = event(&s, "ev-2", BASE);

    let doc = s
        .add_search_doc(
            &commit("sd-1"),
            NewSearchDoc {
                event_id: meeting.id.clone(),
                span_key: "seg-0001".to_string(),
                normalized_text: "The pilot contract starts in March".to_string(),
            },
        )
        .unwrap();
    assert!(!doc.existed);
    s.add_search_doc(
        &commit("sd-2"),
        NewSearchDoc {
            event_id: transcript.id.clone(),
            span_key: "seg-0001".to_string(),
            normalized_text: "Jane will send the revised proposal".to_string(),
        },
    )
    .unwrap();
    // Same (event, span) re-delivered: same document.
    let replay = s
        .add_search_doc(
            &commit("sd-3"),
            NewSearchDoc {
                event_id: meeting.id.clone(),
                span_key: "seg-0001".to_string(),
                normalized_text: "The pilot contract starts in March".to_string(),
            },
        )
        .unwrap();
    assert!(replay.existed);
    assert_eq!(replay.value.id, doc.value.id);

    let hits = s.search_documents("pilot contract").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].event_id, meeting.id);
    assert_eq!(
        s.search_documents_hybrid("pilot contract", None).unwrap(),
        hits,
        "hybrid search stays on BM25 when dense recall is not configured"
    );

    // Natural-language questions are split into independently searchable
    // terms. A document containing either term must be recalled.
    let either = s
        .search_documents("when does the revised proposal start")
        .unwrap();
    assert_eq!(either.len(), 2);

    // Korean particles are removed before the term is searched.
    s.add_search_doc(
        &commit("sd-4"),
        NewSearchDoc {
            event_id: transcript.id.clone(),
            span_key: "seg-0002".to_string(),
            normalized_text: "민성이 회의에서 결정했다".to_string(),
        },
    )
    .unwrap();
    assert_eq!(s.search_documents("민성이 회의에서").unwrap().len(), 1);

    // Short queries return nothing instead of guessing.
    assert!(s.search_documents("pi").unwrap().is_empty());

    // Revoking the source hides its documents from the span index.
    s.revoke_event(&commit("rv-1"), &meeting.id).unwrap();
    assert!(s.search_documents("pilot contract").unwrap().is_empty());
    let other = s.search_documents("revised proposal").unwrap();
    assert_eq!(other.len(), 1, "unrelated documents stay searchable");
}

#[test]
fn gesture_receipts_marks_and_dedup() {
    let s = store();
    let meeting = event(&s, "ev-1", BASE);
    let input = GestureInput {
        user_id: "user-1".to_string(),
        collection_id: "personal-01".to_string(),
        origin: "desktop".to_string(),
        command_id: "cmd-01".to_string(),
        request_hash: "req-hash".to_string(),
        target_ref: json!({ "threadId": "thread-01", "messageId": "msg-42" }).to_string(),
        action: "remember".to_string(),
        mapping_version: 1,
        state: "accepted".to_string(),
        memory_ref: Some(meeting.id.clone()),
        run_id: None,
    };

    let first = s.add_gesture_receipt(input.clone()).unwrap();
    assert!(!first.existed);

    let replay = s.add_gesture_receipt(input.clone()).unwrap();
    assert!(replay.existed);
    assert_eq!(replay.value.gesture_id, first.value.gesture_id);

    let mut conflicting = input.clone();
    conflicting.request_hash = "other-body".to_string();
    assert!(s.add_gesture_receipt(conflicting).is_err());

    // The Brain-side projection dedups on the action-family tuple.
    let mark_input = GestureMarkInput {
        gesture_id: first.value.gesture_id.clone(),
        user_id: "user-1".to_string(),
        collection_id: "personal-01".to_string(),
        action_family: "remember".to_string(),
        canonical_target: "thread-01/msg-42/rev-3".to_string(),
        event_id: meeting.id.clone(),
    };
    let mark = s
        .record_gesture_mark(&commit("gm-1"), mark_input.clone())
        .unwrap();
    assert!(!mark.existed);
    let mark_replay = s
        .record_gesture_mark(&commit("gm-2"), mark_input.clone())
        .unwrap();
    assert!(mark_replay.existed);
    assert_eq!(mark_replay.value.id, mark.value.id);

    // A different gesture id for the same target tuple reuses the stored
    // mark, per the doc's receipt-reuse rule.
    let second_receipt = s
        .add_gesture_receipt(GestureInput {
            command_id: "cmd-02".to_string(),
            request_hash: "req-hash-2".to_string(),
            ..input.clone()
        })
        .unwrap();
    let reused = s
        .record_gesture_mark(
            &commit("gm-3"),
            GestureMarkInput {
                gesture_id: second_receipt.value.gesture_id.clone(),
                ..mark_input
            },
        )
        .unwrap();
    assert!(reused.existed);
    assert_eq!(reused.value.id, mark.value.id);
    assert_eq!(
        reused.value.gesture_id, mark.value.gesture_id,
        "the stored mark is reused, not replaced"
    );

    let fetched = s.get_gesture_receipt(&first.value.gesture_id).unwrap();
    assert_eq!(fetched, first.value);
    let fetched_mark = s.get_gesture_mark(&mark.value.id).unwrap();
    assert_eq!(fetched_mark, mark.value);
    assert!(s.get_gesture_receipt("missing").is_err());
    assert!(s.get_gesture_mark("missing").is_err());

    let blank = s.add_gesture_receipt(GestureInput {
        action: String::new(),
        ..input
    });
    assert!(blank.is_err());
}

#[test]
fn event_and_commit_dedup() {
    let s = store();
    let input = NewEvent {
        channel: EventChannel::Telegram,
        source_account: "bot".to_string(),
        source_object: "chat-1".to_string(),
        source_revision: "1".to_string(),
        segment_key: "msg-7".to_string(),
        thread_key: None,
        occurred_at: BASE,
        trust: EventTrust::Verified,
        source_ref: json!({ "text": "hello" }),
        content_hash: "h".to_string(),
    };

    let first = s.record_event(&commit("ev-1"), input.clone()).unwrap();
    assert!(!first.existed);

    // Same source identity re-delivered under a new command: same row.
    let redelivered = s.record_event(&commit("ev-2"), input.clone()).unwrap();
    assert!(redelivered.existed);
    assert_eq!(redelivered.value.id, first.value.id);

    // Same commit replayed: same row, marked as existing.
    let replay = s.record_event(&commit("ev-1"), input.clone()).unwrap();
    assert!(replay.existed);
    assert_eq!(replay.value.id, first.value.id);

    // The same command id with a different request hash is a conflict.
    let mut edited = input.clone();
    edited.content_hash = "changed".to_string();
    let conflict = s.record_event(
        &Commit::new("test-device", "cmd-ev-1", "different-body"),
        edited,
    );
    assert!(conflict.is_err());

    // Entity dedup behaves the same way.
    let entity = s
        .create_entity(&commit("p-1"), EntityKind::Person, "Jane Doe")
        .unwrap();
    let entity_replay = s
        .create_entity(&commit("p-1"), EntityKind::Person, "Jane Doe")
        .unwrap();
    assert!(entity_replay.existed);
    assert_eq!(entity_replay.value.id, entity.value.id);
    let entity_conflict = s.create_entity(
        &Commit::new("test-device", "cmd-p-1", "different-body"),
        EntityKind::Person,
        "Jane Doe",
    );
    assert!(entity_conflict.is_err());

    // Empty commit fields are rejected before touching the ledger.
    let blank = s.create_entity(&Commit::new("", "cmd", "hash"), EntityKind::Person, "X");
    assert!(blank.is_err());
}

#[test]
fn change_feed_publishes_affected_entities_in_commit_order() {
    let s = store();
    let mut feed = s.subscribe();

    let jane = person(&s, "p-1", "Jane Doe");
    let acme = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Acme Corp")
        .unwrap()
        .value;
    let meeting = event(&s, "ev-1", BASE);

    let first: ChangeEvent = feed.try_recv().expect("create_entity published");
    assert_eq!(first.entity_ids, vec![jane.id.clone()]);
    assert!(first.seq.is_some());
    assert_eq!(first.command_id.as_deref(), Some("cmd-p-1"));
    let second: ChangeEvent = feed.try_recv().expect("second entity published");
    assert_eq!(second.entity_ids, vec![acme.id.clone()]);

    s.add_claim(
        &commit("cl-1"),
        &jane.id,
        NewClaim {
            slot_key: format!("jane.works_at.{}", acme.id),
            predicate: ClaimPredicate::WorksAt,
            object_entity_id: Some(acme.id.clone()),
            value: None,
            valid_from: Some(BASE),
            confidence: 1.0,
            provenance: Provenance::Ai,
            source_event_id: meeting.id.clone(),
            evidence: vec![evidence(&meeting.id)],
        },
    )
    .unwrap();
    let third: ChangeEvent = feed.try_recv().expect("claim published both subjects");
    assert_eq!(third.entity_ids, vec![jane.id.clone(), acme.id.clone()]);

    // A replayed command changes nothing and publishes nothing.
    s.create_entity(&commit("p-1"), EntityKind::Person, "Jane Doe")
        .unwrap();
    let drain = feed.try_recv();
    assert!(drain.is_err(), "no event after replay: {drain:?}");

    // A promise status flip publishes its two parties without commit fields.
    let owner = person(&s, "p-2", "Owner");
    let _ = feed.try_recv().expect("owner creation published");
    let promise = open_promise(&s, "pr-1", &jane.id, &owner.id, "action", &meeting.id, None);
    let _ = feed.try_recv().expect("promise creation published");
    s.set_promise_state(
        &commit("pr-2"),
        &promise.id,
        promise.seq,
        PromiseState::Snoozed { until: BASE },
    )
    .unwrap();
    let flip: ChangeEvent = feed.try_recv().expect("status flip published");
    assert_eq!(flip.command_id.as_deref(), Some("cmd-pr-2"));
    assert!(
        flip.seq.is_some_and(|seq| seq > promise.seq),
        "flips ride their own commit"
    );
    assert_eq!(flip.entity_ids.len(), 2);

    // Gesture receipts touch no entities, so they publish nothing.
    s.add_gesture_receipt(GestureInput {
        user_id: "user-1".to_string(),
        collection_id: "personal-01".to_string(),
        origin: "desktop".to_string(),
        command_id: "cmd-01".to_string(),
        request_hash: "hash".to_string(),
        target_ref: "{}".to_string(),
        action: "remember".to_string(),
        mapping_version: 1,
        state: "accepted".to_string(),
        memory_ref: None,
        run_id: None,
    })
    .unwrap();
    assert!(
        feed.try_recv().is_err(),
        "gestures publish no entity change"
    );

    // Dropping the receiver prunes the subscriber; the store keeps working,
    // and a fresh subscription sees the writes made after it joined.
    drop(feed);
    let _ = person(&s, "p-3", "Sam Lee");
    let mut again = s.subscribe();
    let _ = person(&s, "p-5", "Pat Kim");
    let next: ChangeEvent = again.try_recv().expect("new subscription sees new writes");
    assert_eq!(next.entity_ids.len(), 1);
}

#[test]
fn merge_entities_preserves_the_graph_and_undo_restores_rows() {
    let s = store();
    let alice = person(&s, "p-1", "Alice A");
    let bob = person(&s, "p-2", "Bob B");
    let carol = person(&s, "p-3", "Carol C");
    let owner = person(&s, "p-4", "Owner");
    let acme = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Acme Corp")
        .unwrap()
        .value;
    let meeting = event(&s, "ev-1", BASE);

    s.add_alias(
        &commit("al-1"),
        &alice.id,
        NewAlias {
            kind: AliasKind::Email,
            namespace: "work".to_string(),
            lookup_key: "alice@example.test".to_string(),
            verified: true,
            valid_from: BASE,
            valid_to: None,
        },
        &meeting.id,
    )
    .unwrap();
    s.add_alias(
        &commit("al-2"),
        &bob.id,
        NewAlias {
            kind: AliasKind::Email,
            namespace: "work".to_string(),
            lookup_key: "bob@example.test".to_string(),
            verified: true,
            valid_from: BASE,
            valid_to: None,
        },
        &meeting.id,
    )
    .unwrap();

    fact_claim(
        &s,
        "cl-1",
        &alice.id,
        "alice.role",
        ClaimPredicate::Role,
        json!("Founder"),
        BASE,
        &meeting.id,
    );
    s.add_claim(
        &commit("cl-2"),
        &alice.id,
        NewClaim {
            slot_key: format!("alice.works_at.{}", acme.id),
            predicate: ClaimPredicate::WorksAt,
            object_entity_id: Some(acme.id.clone()),
            value: None,
            valid_from: Some(BASE),
            confidence: 1.0,
            provenance: Provenance::User,
            source_event_id: meeting.id.clone(),
            evidence: vec![evidence(&meeting.id)],
        },
    )
    .unwrap();

    s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: alice.id.clone(),
        kind: SignalKind::Give,
        event_id: meeting.id.clone(),
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: Some(2),
    })
    .unwrap();
    let to_owner = open_promise(
        &s,
        "pr-2",
        &alice.id,
        &owner.id,
        "Alice owes the owner",
        &meeting.id,
        None,
    );

    s.link_event_entity(
        &commit("link-1"),
        &meeting.id,
        &alice.id,
        EventRole::Attendee,
    )
    .unwrap();

    let merged = s
        .merge_entities(&commit("mg-1"), &alice.id, &bob.id, &meeting.id)
        .unwrap();
    assert!(!merged.existed);
    assert_eq!(merged.value.id, bob.id);

    let people = s.list_people().unwrap();
    let names: Vec<&str> = people.iter().map(|p| p.display_name.as_str()).collect();
    assert!(
        !names.contains(&"Alice A"),
        "merged entity leaves list_people: {names:?}"
    );
    assert!(names.contains(&"Bob B"));

    let bob_aliases = s.list_aliases(&bob.id).unwrap();
    let keys: Vec<&str> = bob_aliases.iter().map(|a| a.lookup_key.as_str()).collect();
    assert!(keys.contains(&"alice@example.test"));
    assert!(keys.contains(&"bob@example.test"));

    let bob_claims = s.claims_for_subject(&bob.id, None).unwrap();
    assert_eq!(bob_claims.len(), 2, "claims follow the merge");

    let dossier = s.get_dossier_as_of(&bob.id, BASE + 86_400_000).unwrap();
    assert_eq!(dossier.facts.len(), 2);
    assert_eq!(dossier.recent_events.len(), 1);
    assert_eq!(dossier.recent_events[0].roles, vec![EventRole::Attendee]);
    assert_eq!(
        dossier.open_promises_as_promisor.len(),
        1,
        "the promise owed to the owner moved"
    );
    assert_eq!(dossier.open_promises_as_promisor[0].id, to_owner.id);
    assert_eq!(dossier.recent_signals.len(), 1, "signals follow the merge");
    assert_eq!(dossier.recent_signals[0].viewer_id, owner.id);

    // Re-merging onto the same target replays; a different target conflicts.
    let replay = s
        .merge_entities(&commit("mg-1"), &alice.id, &bob.id, &meeting.id)
        .unwrap();
    assert!(replay.existed);
    let conflict = s.merge_entities(&commit("mg-2"), &alice.id, &carol.id, &meeting.id);
    assert!(conflict.is_err());

    let self_merge = s.merge_entities(&commit("mg-3"), &bob.id, &bob.id, &meeting.id);
    assert!(self_merge.is_err());

    assert_eq!(s.search("Alice A").unwrap().entities, vec![bob.clone()]);
    assert_eq!(s.get_entity(&alice.id).unwrap(), bob);

    let after = open_promise(
        &s,
        "after",
        &alice.id,
        &carol.id,
        "New commitment",
        &meeting.id,
        None,
    );
    assert_eq!(after.promisor_id, bob.id);
    let seq = s.latest_person_merge(&bob.id).unwrap().unwrap();
    s.undo_person_merge(&commit("undo"), &bob.id, seq).unwrap();
    s.undo_person_merge(&commit("undo"), &bob.id, seq).unwrap();
    assert_eq!(s.get_entity(&alice.id).unwrap(), alice);
    assert_eq!(s.search("Alice A").unwrap().entities, vec![alice.clone()]);
    assert_eq!(
        s.list_aliases(&alice.id).unwrap()[0].lookup_key,
        "alice@example.test"
    );
    assert_eq!(s.claims_for_subject(&alice.id, None).unwrap().len(), 2);
    let dossier = s.get_dossier_as_of(&alice.id, BASE + 86_400_000).unwrap();
    assert_eq!(dossier.recent_signals.len(), 1);
    assert_eq!(dossier.recent_events[0].roles, vec![EventRole::Attendee]);
    assert_eq!(s.list_promises(Some(&alice.id)).unwrap(), vec![to_owner]);
    assert_eq!(s.list_promises(Some(&bob.id)).unwrap(), vec![after]);
}

#[test]
fn a_promise_between_the_pair_blocks_the_join_without_losing_history() {
    let s = store();
    let a = person(&s, "a", "Remy Cole");
    let b = person(&s, "b", "Remy");
    let source = event(&s, "source", BASE);
    let cross = open_promise(
        &s,
        "cross",
        &a.id,
        &b.id,
        "Send the draft",
        &source.id,
        None,
    );
    let history = s.promise_history(&cross.id).unwrap();
    assert!(matches!(
        s.merge_entities(&commit("join"), &b.id, &a.id, &source.id),
        Err(arca_brain::BrainError::Conflict(_))
    ));
    assert_eq!(s.list_promises(None).unwrap(), vec![cross.clone()]);
    assert_eq!(s.promise_history(&cross.id).unwrap(), history);
    assert_eq!(s.get_entity(&b.id).unwrap(), b);
}

#[test]
fn chained_joins_keep_all_employers_and_only_the_latest_role() {
    let s = store();
    let a = person(&s, "a", "Avery");
    let b = person(&s, "b", "Avery Bell");
    let c = person(&s, "c", "Avery C Bell");
    let source = event(&s, "source", BASE);
    let observe = |tag: &str, subject: &str, at: i64| {
        let org = s
            .create_entity(&commit(&format!("org-{tag}")), EntityKind::Org, tag)
            .unwrap()
            .value;
        let role = fact_claim(
            &s,
            &format!("role-{tag}"),
            subject,
            &format!("{subject}\u{1f}role"),
            ClaimPredicate::Role,
            json!(tag),
            at,
            &source.id,
        );
        let edge = s
            .add_claim(
                &commit(&format!("edge-{tag}")),
                subject,
                NewClaim {
                    slot_key: format!("{subject}\u{1f}works_at\u{1f}{}", org.id),
                    predicate: ClaimPredicate::WorksAt,
                    object_entity_id: Some(org.id),
                    value: None,
                    valid_from: Some(at),
                    confidence: 1.0,
                    provenance: Provenance::User,
                    source_event_id: source.id.clone(),
                    evidence: vec![evidence(&source.id)],
                },
            )
            .unwrap()
            .value;
        [role, edge]
    };
    let current = |id: &str| {
        s.claims_for_subject(id, None)
            .unwrap()
            .into_iter()
            .filter(|claim| claim.valid_to.is_none() && claim.recorded_to.is_none())
            .map(|claim| claim.id)
            .collect::<Vec<_>>()
    };
    let original_a = observe("first", &a.id, BASE);
    let original_b = observe("second", &b.id, BASE + 1);
    let original_c = observe("third", &c.id, BASE + 2);
    s.merge_entities(&commit("join-a"), &a.id, &b.id, &source.id)
        .unwrap();
    let first = s.latest_person_merge(&b.id).unwrap().unwrap();
    let first_page = vec![
        original_a[1].id.clone(),
        original_b[0].id.clone(),
        original_b[1].id.clone(),
    ];
    assert_eq!(current(&a.id), first_page);
    assert!(
        s.claims_as_of(&a.id, BASE + 1, original_b[1].recorded_from)
            .unwrap()
            .iter()
            .all(|claim| original_b.iter().all(|other| other.id != claim.id)),
        "a read made before the join must not include the survivor's unrelated claims"
    );
    assert_eq!(
        s.claims_for_subject(&a.id, None).unwrap()[0].valid_to,
        Some(BASE + 1)
    );
    assert_eq!(
        s.claims_as_of(&a.id, BASE + 1, original_b[1].recorded_from)
            .unwrap(),
        original_a
    );

    s.merge_entities(&commit("join-b"), &b.id, &c.id, &source.id)
        .unwrap();
    let second = s.latest_person_merge(&c.id).unwrap().unwrap();
    assert_eq!(
        current(&a.id),
        vec![
            original_a[1].id.clone(),
            original_b[1].id.clone(),
            original_c[0].id.clone(),
            original_c[1].id.clone()
        ]
    );
    assert!(
        matches!(s.undo_person_merge(&commit("too-early"), &c.id, first),
        Err(arca_brain::BrainError::Conflict(message)) if message == "Undo the more recent join first.")
    );
    let new = observe("fourth", &a.id, BASE + 3);
    assert_eq!(
        current(&c.id),
        vec![
            original_a[1].id.clone(),
            original_b[1].id.clone(),
            original_c[1].id.clone(),
            new[0].id.clone(),
            new[1].id.clone()
        ]
    );
    s.undo_person_merge(&commit("undo-b"), &c.id, second)
        .unwrap();
    assert_eq!(current(&b.id), first_page);
    assert_eq!(
        current(&c.id),
        vec![
            original_c[1].id.clone(),
            new[0].id.clone(),
            new[1].id.clone()
        ]
    );
    s.undo_person_merge(&commit("undo-a"), &b.id, first)
        .unwrap();
    assert_eq!(s.claims_for_subject(&a.id, None).unwrap(), original_a);
    assert_eq!(s.claims_for_subject(&b.id, None).unwrap(), original_b);
}

#[test]
fn a_join_chooses_the_newest_role_with_unrevoked_support() {
    let s = store();
    let a = person(&s, "a", "Avery");
    let b = person(&s, "b", "Avery Bell");
    let original = event(&s, "original", BASE);
    let support = event(&s, "support", BASE);
    let add = |tag: &str, subject: &str, at: i64, source: &str, evidence_id: &str| {
        s.add_claim(
            &commit(tag),
            subject,
            NewClaim {
                slot_key: format!("{subject}\u{1f}role"),
                predicate: ClaimPredicate::Role,
                object_entity_id: None,
                value: Some(json!(tag)),
                valid_from: Some(at),
                confidence: 1.0,
                provenance: Provenance::User,
                source_event_id: source.into(),
                evidence: vec![evidence(evidence_id)],
            },
        )
        .unwrap()
        .value
    };
    let visible = add("visible", &a.id, BASE, &original.id, &support.id);
    add("revoked", &b.id, BASE + 1, &support.id, &original.id);
    s.revoke_event(&commit("revoke"), &original.id).unwrap();
    s.merge_entities(&commit("join"), &a.id, &b.id, &support.id)
        .unwrap();
    let facts = s.get_dossier_as_of(&b.id, BASE + 1).unwrap().facts;
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].id, visible.id);
}

#[test]
fn a_join_change_names_the_user_command_and_notifies_counterparties() {
    let s = store();
    let a = person(&s, "a", "Avery");
    let b = person(&s, "b", "Avery Bell");
    let other = person(&s, "other", "Zoe");
    let signal_peer = person(&s, "signal-peer", "Mira");
    let source = event(&s, "source", BASE);
    open_promise(
        &s,
        "promise",
        &a.id,
        &other.id,
        "Share the notes",
        &source.id,
        None,
    );
    s.add_signal(SignalInput {
        viewer_id: signal_peer.id.clone(),
        person_id: a.id.clone(),
        kind: SignalKind::Give,
        event_id: source.id,
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: Some(2),
    })
    .unwrap();
    let mut feed = s.subscribe();
    let review = NewEvent {
        channel: EventChannel::User,
        source_account: "local".into(),
        source_object: "join-review".into(),
        source_revision: "1".into(),
        segment_key: "person-review".into(),
        thread_key: None,
        occurred_at: BASE,
        trust: EventTrust::Direct,
        source_ref: json!(null),
        content_hash: "join-review".into(),
    };
    s.dismiss_same_person(&commit("dismiss"), &a.id, &b.id)
        .unwrap();
    feed.try_recv().unwrap();
    s.merge_people_with_event(&commit("join"), &a.id, &b.id, &commit("join-event"), review)
        .unwrap();
    let seq = s.latest_person_merge(&b.id).unwrap().unwrap();
    let change = feed.try_recv().unwrap();
    assert_eq!(change.command_id.as_deref(), Some("cmd-join"));
    assert_eq!(change.seq, Some(seq));
    assert!(!change.entity_ids.contains(&a.id));
    for id in [&b.id, &other.id, &signal_peer.id] {
        assert!(change.entity_ids.contains(id));
    }
    s.dismiss_same_person(&commit("dismiss"), &a.id, &b.id)
        .unwrap();
    assert!(feed.try_recv().is_err());
    let input = NewAlias {
        kind: AliasKind::Name,
        namespace: "test".into(),
        lookup_key: "Avie".into(),
        verified: false,
        valid_from: BASE,
        valid_to: None,
    };
    let source = event(&s, "alias-event", BASE);
    let written = s
        .add_alias(&commit("alias"), &a.id, input.clone(), &source.id)
        .unwrap()
        .value;
    feed.try_recv().unwrap();
    s.undo_person_merge(&commit("undo"), &b.id, seq).unwrap();
    let change = feed.try_recv().unwrap();
    for id in [&a.id, &b.id, &other.id, &signal_peer.id] {
        assert!(change.entity_ids.contains(id));
    }
    assert_eq!(
        s.add_alias(&commit("alias"), &a.id, input, &source.id)
            .unwrap()
            .value,
        written
    );
    assert!(feed.try_recv().is_err());
}

#[test]
fn cross_person_signal_is_hidden_only_while_joined() {
    let s = store();
    let a = person(&s, "a", "Remy Cole");
    let b = person(&s, "b", "Remy");
    let source = event(&s, "source", BASE);
    s.add_signal(SignalInput {
        viewer_id: a.id.clone(),
        person_id: b.id.clone(),
        kind: SignalKind::Give,
        event_id: source.id,
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: Some(2),
    })
    .unwrap();
    let review = NewEvent {
        channel: EventChannel::User,
        source_account: "local".into(),
        source_object: "blocked-join".into(),
        source_revision: "1".into(),
        segment_key: "person-review".into(),
        thread_key: None,
        occurred_at: BASE,
        trust: EventTrust::Direct,
        source_ref: serde_json::Value::Null,
        content_hash: "blocked-join".into(),
    };
    s.merge_people_with_event(&commit("join"), &b.id, &a.id, &commit("join-event"), review)
        .unwrap();
    assert_eq!(
        s.import_events(EventChannel::User, "local", Some("blocked-join"), false, 1)
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.get_dossier_as_of(&a.id, BASE)
            .unwrap()
            .recent_signals
            .is_empty()
    );
    s.undo_person_merge(
        &commit("undo"),
        &a.id,
        s.latest_person_merge(&a.id).unwrap().unwrap(),
    )
    .unwrap();
    assert_eq!(
        s.get_dossier_as_of(&b.id, BASE)
            .unwrap()
            .recent_signals
            .len(),
        1
    );
    assert_eq!(s.get_entity(&b.id).unwrap(), b);
}

#[test]
fn same_person_review_reattaches_57_of_88_promises_in_a_196_person_store() {
    let s = store();
    let owner = person(&s, "owner", "Me");
    let other = person(&s, "other", "Remy Cole");
    let other_two = person(&s, "other-2", "Ariel Gray");
    let names = ["Nari Blake", "Nari", "나유림", "유림"];
    let duplicates: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| person(&s, &format!("variant-{i}"), name))
        .collect();
    for i in 0..189 {
        person(&s, &format!("person-{i}"), &format!("Guest {i}"));
    }
    let source = event(&s, "source", BASE);
    for i in 0..88 {
        let promisor = if i < 57 {
            &duplicates[i % 4].id
        } else {
            &other_two.id
        };
        open_promise(
            &s,
            &format!("promise-{i}"),
            promisor,
            &other.id,
            "Send the draft",
            &source.id,
            None,
        );
    }
    let ledger = s.list_promises(None).unwrap();
    let people = s.list_people().unwrap();
    let owner_names = vec!["Nari Blake".to_owned(), "나유림".to_owned()];
    assert_eq!(
        s.same_person_candidate(&duplicates[1].id, &owner.id, &owner_names)
            .unwrap(),
        Some(owner.clone())
    );
    s.dismiss_same_person(&commit("different"), &owner.id, &duplicates[1].id)
        .unwrap();
    assert_ne!(
        s.same_person_candidate(&duplicates[1].id, &owner.id, &owner_names)
            .unwrap(),
        Some(owner.clone())
    );
    println!(
        "before: {} people, {} promises, {} attached to owner",
        people.len(),
        ledger.len(),
        s.list_promises(Some(&owner.id)).unwrap().len()
    );
    assert_eq!(
        (
            people.len(),
            ledger.len(),
            s.list_promises(Some(&owner.id)).unwrap().len()
        ),
        (196, 88, 0)
    );
    let mut joins = Vec::new();
    for (i, duplicate) in duplicates.iter().enumerate() {
        s.merge_entities(
            &commit(&format!("join-{i}")),
            &duplicate.id,
            &owner.id,
            &source.id,
        )
        .unwrap();
        joins.push(s.latest_person_merge(&owner.id).unwrap().unwrap());
    }
    let after = (
        s.list_people().unwrap().len(),
        s.list_promises(None).unwrap().len(),
        s.list_promises(Some(&owner.id)).unwrap().len(),
    );
    println!(
        "joined: {} people, {} promises, {} attached to owner",
        after.0, after.1, after.2
    );
    assert_eq!(after, (192, 88, 57));
    for seq in joins.into_iter().rev() {
        s.undo_person_merge(&commit(&format!("undo-{seq}")), &owner.id, seq)
            .unwrap();
    }
    assert_eq!(s.list_people().unwrap(), people);
    assert_eq!(s.list_promises(None).unwrap(), ledger);
    let restored = s.list_promises(Some(&owner.id)).unwrap();
    assert!(restored.is_empty());
    println!(
        "undone: {} people, {} promises, {} attached to owner; person and promise rows identical",
        people.len(),
        ledger.len(),
        restored.len()
    );
}

#[test]
#[allow(clippy::too_many_arguments)] // the signal helper mirrors the doc's row
fn relationship_temperature_and_contact_heat() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let jane = person(&s, "p-2", "Jane Doe");
    let sam = person(&s, "p-3", "Sam Lee");
    let day = 86_400_000;

    let e = event(&s, "ev-1", BASE - 200 * day);
    let e2 = event(&s, "ev-2", BASE - 3 * day);
    let e3 = event(&s, "ev-3", BASE - 10 * day);
    let e4 = event(&s, "ev-4", BASE - 2 * day);
    let e5 = event(&s, "ev-5", BASE - day);
    let e6 = event(&s, "ev-6", BASE);
    let add = |viewer: &str,
               person: &str,
               kind: SignalKind,
               weight: Option<i64>,
               at: i64,
               event_id: &str,
               reply_to: Option<&str>,
               reply_ms: Option<i64>| {
        s.add_signal(SignalInput {
            viewer_id: viewer.to_string(),
            person_id: person.to_string(),
            kind,
            event_id: event_id.to_string(),
            occurred_at: at,
            reply_to_event_id: reply_to.map(|id| id.to_string()),
            reply_ms,
            weight,
        })
        .unwrap();
    };
    // One help per event: (viewer, person, kind, event) is the identity.
    add(
        &owner.id,
        &jane.id,
        SignalKind::Take,
        Some(3),
        BASE - 30 * day,
        &e2.id,
        None,
        None,
    );
    add(
        &owner.id,
        &jane.id,
        SignalKind::Give,
        Some(1),
        BASE - 10 * day,
        &e3.id,
        None,
        None,
    );
    add(
        &owner.id,
        &jane.id,
        SignalKind::Give,
        Some(1),
        BASE - 2 * day,
        &e4.id,
        None,
        None,
    );
    add(
        &owner.id,
        &jane.id,
        SignalKind::Give,
        Some(2),
        BASE - day,
        &e5.id,
        None,
        None,
    );
    // Outside the 90-day window.
    add(
        &owner.id,
        &jane.id,
        SignalKind::Take,
        Some(1),
        BASE - 200 * day,
        &e.id,
        None,
        None,
    );

    // Duplicate observation of the same help deduplicates.
    let again = s
        .add_signal(SignalInput {
            viewer_id: owner.id.clone(),
            person_id: jane.id.clone(),
            kind: SignalKind::Give,
            event_id: e5.id.clone(),
            occurred_at: BASE - day,
            reply_to_event_id: None,
            reply_ms: None,
            weight: Some(2),
        })
        .unwrap();
    assert!(again.existed);

    let temp: RelationshipTemperature = s
        .relationship_temperature_as_of(&owner.id, &jane.id, BASE)
        .unwrap();
    assert_eq!(temp.samples, 4);
    let expected_give = 1.0 * 0.5f64.powf(10.0 / 45.0)
        + 1.0 * 0.5f64.powf(2.0 / 45.0)
        + 2.0 * 0.5f64.powf(1.0 / 45.0);
    let expected_take = 3.0 * 0.5f64.powf(30.0 / 45.0);
    assert!(
        (temp.give - expected_give).abs() < 1e-9,
        "give {} vs {expected_give}",
        temp.give
    );
    assert!(
        (temp.take - expected_take).abs() < 1e-9,
        "take {} vs {expected_take}",
        temp.take
    );
    let expected_balance = (expected_give - expected_take) / (expected_give + expected_take);
    assert!((temp.balance.unwrap() - expected_balance).abs() < 1e-9);

    // Too few observed helps: insufficient observation.
    add(
        &owner.id,
        &sam.id,
        SignalKind::Give,
        Some(3),
        BASE - day,
        &e.id,
        None,
        None,
    );
    let sparse = s
        .relationship_temperature_as_of(&owner.id, &sam.id, BASE)
        .unwrap();
    assert_eq!(sparse.samples, 1);
    assert_eq!(sparse.balance, None);

    // Contact heat: same-day contact counts once, the 200-day-old day is out.
    add(
        &owner.id,
        &jane.id,
        SignalKind::DirectContact,
        None,
        BASE - day,
        &e6.id,
        None,
        None,
    );
    add(
        &owner.id,
        &jane.id,
        SignalKind::DirectContact,
        None,
        BASE - day + 1,
        &e5.id,
        None,
        None,
    );
    add(
        &owner.id,
        &jane.id,
        SignalKind::DirectContact,
        None,
        BASE - 3 * day,
        &e2.id,
        None,
        None,
    );
    let heat: ContactHeat = s.contact_heat_as_of(&owner.id, &jane.id, BASE).unwrap();
    assert_eq!(heat.contact_days, 2);
    // Mirror the day-bucket arithmetic: a day is (occurred_at / DAY_MS), so
    // ages are measured from the bucket start, not from the raw timestamps.
    let expected_heat = [(BASE - day) / day, (BASE - 3 * day) / day]
        .iter()
        .map(|bucket| {
            let age_days = (BASE - bucket * day).max(0) as f64 / day as f64;
            0.5f64.powf(age_days / 30.0)
        })
        .sum::<f64>();
    assert!((heat.heat - expected_heat).abs() < 1e-9);

    // Reply signals validate their pair.
    let missing_reply = s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: sam.id.clone(),
        kind: SignalKind::Reply,
        event_id: e.id.clone(),
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: None,
    });
    assert!(missing_reply.is_err());
    add(
        &owner.id,
        &sam.id,
        SignalKind::Reply,
        None,
        BASE,
        &e.id,
        Some(&e2.id),
        Some(4_200),
    );
    let weighted_reply = s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: sam.id.clone(),
        kind: SignalKind::Reply,
        event_id: e2.id.clone(),
        occurred_at: BASE,
        reply_to_event_id: Some(e2.id.clone()),
        reply_ms: Some(4_200),
        weight: Some(2),
    });
    assert!(weighted_reply.is_err(), "replies carry no weight");
    let self_pair = s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: owner.id.clone(),
        kind: SignalKind::Give,
        event_id: e.id.clone(),
        occurred_at: BASE,
        reply_to_event_id: None,
        reply_ms: None,
        weight: Some(1),
    });
    assert!(self_pair.is_err());
}

#[test]
fn provenance_filters_for_badges() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let meeting = event(&s, "ev-1", BASE);
    fact_claim(
        &s,
        "cl-1",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("CTO"),
        BASE,
        &meeting.id,
    );
    let ai_claim = s
        .add_claim(
            &commit("cl-2"),
            &jane.id,
            NewClaim {
                slot_key: "jane.funding".to_string(),
                predicate: ClaimPredicate::Affiliation,
                object_entity_id: None,
                value: Some(json!("Series A")),
                valid_from: Some(BASE),
                confidence: 0.6,
                provenance: Provenance::Ai,
                source_event_id: meeting.id.clone(),
                evidence: vec![evidence(&meeting.id)],
            },
        )
        .unwrap()
        .value;

    let ai = s
        .claims_for_subject(&jane.id, Some(Provenance::Ai))
        .unwrap();
    assert_eq!(ai.len(), 1);
    assert_eq!(ai[0].slot_key, "jane.funding");
    let user = s
        .claims_for_subject(&jane.id, Some(Provenance::User))
        .unwrap();
    assert_eq!(user.len(), 1);
    assert_eq!(user[0].slot_key, "jane.role");
    let all = s.claims_for_subject(&jane.id, None).unwrap();
    assert_eq!(all.len(), 2);

    // The confirmation path: supersede the AI claim with verified provenance.
    let e2 = event(&s, "ev-2", BASE);
    let confirmed = s
        .supersede_claim(
            &commit("cl-3"),
            &ai_claim.id,
            ClaimCorrection {
                object_entity_id: None,
                value: Some(json!("Series A")),
                valid_from: Some(BASE + 86_400_000),
                confidence: 1.0,
                provenance: Provenance::Verified,
                source_event_id: e2.id.clone(),
                evidence: vec![evidence(&e2.id)],
            },
        )
        .unwrap()
        .value;
    assert_eq!(confirmed.provenance, Provenance::Verified);
    // History keeps the AI row for its interval, but the current fact reads
    // verified: the dossier badge flips after confirmation.
    let current = s
        .claims_as_of(&jane.id, BASE + 365 * 86_400_000, s.current_seq().unwrap())
        .unwrap();
    assert_eq!(current.len(), 2);
    let funding = current
        .iter()
        .find(|c| c.slot_key == "jane.funding")
        .unwrap();
    assert_eq!(funding.provenance, Provenance::Verified);
    let verified = s
        .claims_for_subject(&jane.id, Some(Provenance::Verified))
        .unwrap();
    assert_eq!(verified.len(), 1);
}

#[test]
fn verified_alias_identity_conflicts() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let sam = person(&s, "p-2", "Sam Lee");
    let e1 = event(&s, "ev-1", BASE);
    let alias_input = |verified: bool| NewAlias {
        kind: AliasKind::Email,
        namespace: "work".to_string(),
        lookup_key: "shared@example.test".to_string(),
        verified,
        valid_from: BASE,
        valid_to: None,
    };

    let first = s
        .add_alias(&commit("al-1"), &jane.id, alias_input(true), &e1.id)
        .unwrap();
    assert!(!first.existed);
    // Same identity, same entity, new command: already present.
    let again = s
        .add_alias(&commit("al-2"), &jane.id, alias_input(true), &e1.id)
        .unwrap();
    assert!(again.existed);
    // Same identity, different entity: conflict.
    let stolen = s.add_alias(&commit("al-3"), &sam.id, alias_input(true), &e1.id);
    assert!(stolen.is_err());
    // Unverified duplicates on another entity are allowed.
    let loose = s
        .add_alias(&commit("al-4"), &sam.id, alias_input(false), &e1.id)
        .unwrap();
    assert!(!loose.existed);
    // A name alias cannot be verified.
    let bad_kind = s.add_alias(
        &commit("al-5"),
        &sam.id,
        NewAlias {
            kind: AliasKind::Name,
            namespace: "speaker".to_string(),
            lookup_key: "SL".to_string(),
            verified: true,
            valid_from: BASE,
            valid_to: None,
        },
        &e1.id,
    );
    assert!(bad_kind.is_err());
    let expired = s.add_alias(
        &commit("al-6"),
        &sam.id,
        NewAlias {
            kind: AliasKind::Phone,
            namespace: "e164".to_string(),
            lookup_key: "+15550100".to_string(),
            verified: true,
            valid_from: BASE,
            valid_to: Some(BASE - 1),
        },
        &e1.id,
    );
    assert!(expired.is_err());
}

#[test]
fn claim_and_link_input_validation() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let acme = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Acme Corp")
        .unwrap()
        .value;
    let e1 = event(&s, "ev-1", BASE);
    let contradicting = |event_id: &str| ClaimEvidenceInput {
        event_id: event_id.to_string(),
        span: SourceSpan::Record,
        polarity: EvidencePolarity::Contradicts,
        extractor_version: "test-extractor-1".to_string(),
    };
    let claim_input = |_tag: &str,
                       slot: &str,
                       predicate: ClaimPredicate,
                       object: Option<String>,
                       value: Option<serde_json::Value>,
                       confidence: f64,
                       evidence: Vec<ClaimEvidenceInput>| NewClaim {
        slot_key: slot.to_string(),
        predicate,
        object_entity_id: object,
        value,
        valid_from: Some(BASE),
        confidence,
        provenance: Provenance::User,
        source_event_id: e1.id.clone(),
        evidence,
    };

    // Object predicate without an object.
    let missing_object = s.add_claim(
        &commit("cl-bad-1"),
        &jane.id,
        claim_input(
            "1",
            "jane.works_at",
            ClaimPredicate::WorksAt,
            None,
            Some(json!("Acme")),
            1.0,
            vec![evidence(&e1.id)],
        ),
    );
    assert!(missing_object.is_err());

    // Fact predicate with an object.
    let extra_object = s.add_claim(
        &commit("cl-bad-2"),
        &jane.id,
        claim_input(
            "2",
            "jane.role",
            ClaimPredicate::Role,
            Some(acme.id.clone()),
            None,
            1.0,
            vec![evidence(&e1.id)],
        ),
    );
    assert!(extra_object.is_err());

    // Confidence outside [0, 1].
    let bad_confidence = s.add_claim(
        &commit("cl-bad-3"),
        &jane.id,
        claim_input(
            "3",
            "jane.role",
            ClaimPredicate::Role,
            None,
            Some(json!("CTO")),
            1.5,
            vec![evidence(&e1.id)],
        ),
    );
    assert!(bad_confidence.is_err());

    // A claim without supporting evidence would never be readable.
    let no_support = s.add_claim(
        &commit("cl-bad-4"),
        &jane.id,
        claim_input(
            "4",
            "jane.role",
            ClaimPredicate::Role,
            None,
            Some(json!("CTO")),
            0.9,
            vec![contradicting(&e1.id)],
        ),
    );
    assert!(no_support.is_err());

    // Unknown subject or source event.
    let missing_subject = s.add_claim(
        &commit("cl-bad-5"),
        "no-such-entity",
        claim_input(
            "5",
            "x.role",
            ClaimPredicate::Role,
            None,
            Some(json!("CTO")),
            1.0,
            vec![evidence(&e1.id)],
        ),
    );
    assert!(missing_subject.is_err());
    let missing_event = s.add_claim(
        &commit("cl-bad-6"),
        &jane.id,
        claim_input(
            "6",
            "jane.role",
            ClaimPredicate::Role,
            None,
            Some(json!("CTO")),
            1.0,
            vec![evidence("no-such-event")],
        ),
    );
    assert!(missing_event.is_err());

    // Superseding an unknown claim is a not-found; a link dedups.
    let missing_claim = s.supersede_claim(
        &commit("cl-bad-7"),
        "no-such-claim",
        ClaimCorrection {
            object_entity_id: None,
            value: Some(json!("x")),
            valid_from: None,
            confidence: 1.0,
            provenance: Provenance::User,
            source_event_id: e1.id.clone(),
            evidence: vec![evidence(&e1.id)],
        },
    );
    assert!(missing_claim.is_err());

    let first = s
        .link_event_entity(&commit("link-1"), &e1.id, &jane.id, EventRole::Speaker)
        .unwrap();
    assert!(!first.existed);
    let second = s
        .link_event_entity(&commit("link-2"), &e1.id, &jane.id, EventRole::Speaker)
        .unwrap();
    assert!(second.existed);
    // A different role on the same pair is a separate link.
    let third = s
        .link_event_entity(&commit("link-3"), &e1.id, &jane.id, EventRole::Mentioned)
        .unwrap();
    assert!(!third.existed);

    let empty_name = s.create_entity(&commit("p-bad"), EntityKind::Person, "   ");
    assert!(empty_name.is_err());
}

#[test]
fn file_store_reopens_and_keeps_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain.sqlite3");
    let jane_id;
    {
        let s = BrainStore::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4);
        jane_id = person(&s, "p-1", "Jane Doe").id;
    }
    let reopened = BrainStore::open(&path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 4);
    let jane = reopened.get_entity(&jane_id).unwrap();
    assert_eq!(jane.display_name, "Jane Doe");
    let search = reopened.search("Jane").unwrap();
    assert_eq!(search.entities.len(), 1, "FTS content survives a reopen");
    drop(reopened);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 4, "schema version stamped on the file");
}

#[test]
fn migration_from_v1_preserves_rows_and_stamps_v2() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain-v1.sqlite3");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;").unwrap();
        // A valid v1 world: two entities, one commit, one event, one claim,
        // one done promise with evidence, one give signal.
        conn.execute_batch(
            "INSERT INTO commits (recorded_at, device_id, command_id, request_hash)
             VALUES (1700000000000, 'legacy-device', 'legacy-cmd', 'legacy-hash');
            INSERT INTO entities (id, kind, display_name, created_seq)
             VALUES ('legacy-jane', 'person', 'Jane Legacy', 1);
            INSERT INTO entities (id, kind, display_name, created_seq)
             VALUES ('legacy-owner', 'person', 'Owner Legacy', 1);
            INSERT INTO events (id, channel, source_account, source_object, source_revision,
                                segment_key, occurred_at, recorded_seq, trust, source_ref, content_hash)
             VALUES ('legacy-event', 'meeting', 'acct', 'obj', '1', 'seg', 1700000000000, 1,
                     'direct', '{}', 'hash');
            INSERT INTO claims (id, slot_key, subject_id, predicate, object_entity_id, value_json,
                                valid_from, valid_to, recorded_from, recorded_to, superseded_by,
                                confidence, source_event_id)
             VALUES ('legacy-claim', 'jane.role', 'legacy-jane', 'role', NULL, '\"Engineer\"',
                     1700000000000, NULL, 1, NULL, NULL, 0.9, 'legacy-event');
            INSERT INTO promises (id, creditor_id, debtor_id, description, due_date, status,
                                  evidence_event_id, created_seq)
             VALUES ('legacy-promise', 'legacy-owner', 'legacy-jane', 'Send the proposal',
                     1700001000000, 'done', 'legacy-event', 1);
            INSERT INTO relationship_signals (id, viewer_id, person_id, direction, weight,
                                              occurred_at, source_ref)
             VALUES ('legacy-signal', 'legacy-owner', 'legacy-jane', 'give', 2,
                     1700000000000, '{}');
            ",
        )
        .unwrap();
    }

    let s = BrainStore::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 4);

    // Claims gain provenance with the user default and a backfilled evidence row.
    let claims = s.claims_for_subject("legacy-jane", None).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(
        claims[0].provenance,
        Provenance::User,
        "v1 rows migrate as user-asserted"
    );
    let evidence_rows = s.claim_evidence("legacy-claim").unwrap();
    assert_eq!(evidence_rows.len(), 1);
    assert_eq!(evidence_rows[0].event_id, "legacy-event");
    assert_eq!(evidence_rows[0].polarity, EvidencePolarity::Supports);

    // Promises land on the doc shape: promisor/beneficiary, done with evidence.
    let ledger = s.list_promises(None).unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].id, "legacy-promise");
    assert_eq!(ledger[0].promisor_id, "legacy-jane");
    assert_eq!(ledger[0].beneficiary_id, "legacy-owner");
    assert_eq!(ledger[0].action, "Send the proposal");
    assert_eq!(ledger[0].status, PromiseStatus::Done);
    assert_eq!(
        ledger[0].evidence_event_id,
        Some("legacy-event".to_string())
    );
    assert_eq!(ledger[0].due_at, Some(1_700_001_000_000));
    assert_eq!(
        ledger[0].due_timezone,
        Some("UTC".to_string()),
        "v1 UTC due dates keep a zone"
    );
    let history = s.promise_history("legacy-promise").unwrap();
    assert_eq!(history.len(), 1);

    // Signals land on the doc shape pointing at the synthetic legacy event.
    let temp = s
        .relationship_temperature_as_of("legacy-owner", "legacy-jane", 1_700_100_000_000)
        .unwrap();
    assert_eq!(temp.samples, 1);
    assert!(temp.give > 0.0, "the migrated row keeps its give direction");
    assert_eq!(temp.take, 0.0);
    // Signals are the viewer's own observations, not symmetric edges: the
    // reverse perspective has no row of its own.
    let from_jane = s
        .relationship_temperature_as_of("legacy-jane", "legacy-owner", 1_700_100_000_000)
        .unwrap();
    assert_eq!(from_jane.samples, 0);
    assert_eq!(from_jane.balance, None);

    // And the migrated store keeps accepting writes.
    let jane = s.get_entity("legacy-jane").unwrap();
    assert_eq!(jane.display_name, "Jane Legacy");
    let meeting = event(&s, "ev-new", BASE);
    fact_claim(
        &s,
        "cl-new",
        "legacy-jane",
        "jane.title",
        ClaimPredicate::Role,
        json!("CTO"),
        BASE,
        &meeting.id,
    );
    assert_eq!(s.claims_for_subject("legacy-jane", None).unwrap().len(), 2);
    // The v3 rebuild widened the predicates and kept the evidence join.
    fact_claim(
        &s,
        "cl-decision",
        "legacy-jane",
        "jane.decision.launch",
        ClaimPredicate::Decision,
        json!({"text": "We decided to launch on Monday."}),
        BASE,
        &meeting.id,
    );
    assert_eq!(s.memory_index().unwrap().decisions.len(), 1);
}

#[test]
fn v2_store_migrates_to_v3_and_keeps_claims_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain-v2.sqlite3");
    let (jane_id, claim_id);
    {
        let s = BrainStore::open(&path).unwrap();
        let jane = person(&s, "p-v2", "Jane V2");
        let meeting = event(&s, "ev-v2", BASE);
        claim_id = fact_claim(
            &s,
            "cl-v2",
            &jane.id,
            "jane.role",
            ClaimPredicate::Role,
            json!("Engineer"),
            BASE,
            &meeting.id,
        )
        .id;
        jane_id = jane.id;
    }
    {
        // Put the file back on the v2 shape: the old predicate CHECK, stamp 2.
        let conn = rusqlite::Connection::open(&path).unwrap();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'claims'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let old = sql.replace(",\n    'decision','note','preference'", "");
        assert_ne!(old, sql, "fixture rewrote the predicate CHECK");
        conn.execute_batch("PRAGMA writable_schema = ON;").unwrap();
        conn.execute(
            "UPDATE sqlite_master SET sql = ?1 WHERE name = 'claims'",
            [old],
        )
        .unwrap();
        conn.execute_batch("PRAGMA writable_schema = OFF; PRAGMA user_version = 2;")
            .unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let rejected = conn.execute(
            "UPDATE claims SET predicate = 'decision' WHERE id = ?1",
            [&claim_id],
        );
        assert!(
            rejected.is_err(),
            "the v2 fixture rejects the new predicate"
        );
    }
    let s = BrainStore::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 4);
    let claims = s.claims_for_subject(&jane_id, None).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].id, claim_id);
    assert_eq!(s.claim_evidence(&claim_id).unwrap().len(), 1);
    assert_eq!(s.get_dossier(&jane_id).unwrap().facts.len(), 1);
    let meeting = event(&s, "ev-v3", BASE + 1);
    fact_claim(
        &s,
        "cl-v3",
        &jane_id,
        "jane.decision",
        ClaimPredicate::Decision,
        json!({"text": "We decided to ship."}),
        BASE,
        &meeting.id,
    );
    assert_eq!(s.memory_index().unwrap().decisions.len(), 1);
}

#[test]
fn memory_index_orders_by_last_interaction_and_carries_the_company_line() {
    let s = store();
    let jane = person(&s, "p-jane", "Jane Doe");
    let kim = person(&s, "p-kim", "Kim Lee");
    let org = s
        .create_entity(&commit("o-acme"), EntityKind::Org, "Acme")
        .unwrap()
        .value;
    let old = event(&s, "ev-old", BASE);
    let new = event(&s, "ev-new", BASE + 10);
    s.link_event_entity(&commit("l-1"), &old.id, &jane.id, EventRole::Attendee)
        .unwrap();
    s.link_event_entity(&commit("l-2"), &new.id, &kim.id, EventRole::Attendee)
        .unwrap();
    s.add_claim(
        &commit("c-works"),
        &jane.id,
        NewClaim {
            slot_key: "jane.works_at".into(),
            predicate: ClaimPredicate::WorksAt,
            object_entity_id: Some(org.id.clone()),
            value: None,
            valid_from: Some(BASE),
            confidence: 0.9,
            provenance: Provenance::User,
            source_event_id: old.id.clone(),
            evidence: vec![evidence(&old.id)],
        },
    )
    .unwrap();
    let index = s.memory_index().unwrap();
    let names: Vec<_> = index
        .entries
        .iter()
        .map(|e| e.entity.display_name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Kim Lee", "Jane Doe", "Acme"],
        "newest interaction first, never-seen last"
    );
    let jane_row = index
        .entries
        .iter()
        .find(|e| e.entity.id == jane.id)
        .unwrap();
    assert_eq!(
        jane_row.org.as_ref().map(|o| o.display_name.as_str()),
        Some("Acme")
    );
    assert_eq!(jane_row.last_interaction_at, Some(BASE));
    assert_eq!(s.linked_entities(&org.id).unwrap()[0].id, jane.id);
}

#[test]
fn bundled_sqlite_supports_the_documented_features() {
    let s = store();
    assert_eq!(s.schema_version().unwrap(), 4);
    // STRICT tables, json_valid, and trigram FTS5 are the engine features the
    // schema depends on; probe them directly so a bundled downgrade fails
    // loudly here.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .unwrap();
    let parts: Vec<i64> = version.split('.').map(|p| p.parse().unwrap()).collect();
    assert!(
        parts[0] > 3 || (parts[0] == 3 && parts[1] >= 40),
        "sqlite too old: {version}"
    );
    conn.execute_batch(
        "CREATE TABLE probe(x INTEGER NOT NULL) STRICT;
         CREATE VIRTUAL TABLE probe_fts USING fts5(body, tokenize='trigram');
         INSERT INTO probe_fts VALUES ('quarterly contract review');",
    )
    .unwrap();
    let valid: i64 = conn
        .query_row("SELECT json_valid('{\"a\": 1}')", [], |row| row.get(0))
        .unwrap();
    assert_eq!(valid, 1);
    let matched: i64 = conn
        .query_row(
            "SELECT count(*) FROM probe_fts WHERE probe_fts MATCH '\"ract rev\"'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(matched, 1, "trigram substring match works");
}

#[test]
fn vector_mode_degrades_without_the_extension() {
    let s = store();
    assert!(!s.vector_search_enabled().unwrap());
    // Loading a missing file degrades to false instead of failing the store.
    let bogus = std::path::Path::new("/nonexistent/sqlite-vec.dylib");
    assert!(!s.enable_vector_search(bogus).unwrap());
    // Dimension and enabled checks fire before any write.
    let short = vec![0.0_f32; EMBEDDING_DIMENSION - 1];
    assert!(s.set_document_embedding(1, &short).is_err());
    assert!(
        s.search_similar(&vec![0.0_f32; EMBEDDING_DIMENSION], 5)
            .is_err()
    );
}

#[test]
fn rrf_fusion_combines_ranked_lists() {
    let fused = rrf_fuse(&[vec![10, 20, 30], vec![40, 10, 50]]);
    let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids[0], 10, "10 is rank 1 in both lists: {fused:?}");
    let score_of = |id: i64| fused.iter().find(|(doc, _)| *doc == id).unwrap().1;
    assert!((score_of(10) - (1.0 / 61.0 + 1.0 / 62.0)).abs() < 1e-12);
    assert!((score_of(40) - 1.0 / 61.0).abs() < 1e-12);
    assert!((score_of(20) - 1.0 / 62.0).abs() < 1e-12);
    assert!(
        score_of(40) > score_of(20),
        "rank 1 of one list beats rank 2 of another"
    );
    assert!(
        (score_of(30) - score_of(50)).abs() < 1e-12,
        "both are rank 3 of one list"
    );
}

#[test]
fn an_account_collection_rejects_another_owner_when_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain.sqlite3");
    let first = BrainStore::open_for_owner(&path, "account-a").unwrap();
    first
        .create_entity(&Commit::new("test", "1", "h"), EntityKind::Person, "First")
        .unwrap();
    drop(first);
    assert!(BrainStore::open_for_owner(&path, "account-b").is_err());
    assert_eq!(
        BrainStore::open_for_owner(&path, "account-a")
            .unwrap()
            .list_people()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_legacy_collection_with_foreign_reactions_is_not_claimed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain.sqlite3");
    let legacy = BrainStore::open(&path).unwrap();
    legacy
        .add_gesture_receipt(GestureInput {
            user_id: "first".into(),
            collection_id: "chat".into(),
            origin: "desktop".into(),
            command_id: "1".into(),
            request_hash: "h".into(),
            target_ref: "{}".into(),
            action: "reaction:add:ok".into(),
            mapping_version: 1,
            state: "received".into(),
            memory_ref: None,
            run_id: None,
        })
        .unwrap();
    drop(legacy);
    assert!(BrainStore::open_for_owner(&path, "other").is_err());
    assert!(BrainStore::open_for_owner(&path, "first").is_ok());
}

#[test]
fn meeting_email_distinguishes_namesakes_and_links_old_names_after_a_join() {
    let s = store();
    let owner = person(&s, "owner-mail-test", "Me");
    let source = event(&s, "email-test", BASE);
    let resolve = |tag: &str, name: &str, email: Option<&str>, saved: &str| {
        s.resolve_person(
            &commit(tag),
            name,
            email,
            (&owner.id, false),
            Some(arca_brain::MeetingPerson {
                saved: Some(saved),
                row: "participant",
                event: &source.id,
                at: BASE,
            }),
        )
        .unwrap()
    };
    let a = resolve("first-email", "perry knox", Some("first@example.test"), "");
    let b = resolve(
        "second-email",
        "Perry Knox",
        Some("second@example.test"),
        "",
    );
    assert_ne!(a.id, b.id);
    assert_eq!(
        resolve("repeat", "Perry", Some(" FIRST@example.test "), ""),
        a
    );
    assert!(!s.list_aliases(&a.id).unwrap()[0].verified);
    assert!(
        s.same_person_candidate(&a.id, &owner.id, &[])
            .unwrap()
            .is_none()
    );
    let no_email = resolve("ambiguous", "Perry Knox", None, "");
    assert!(no_email.id != a.id && no_email.id != b.id);
    let old = person(&s, "short-perry", "Perry");
    s.merge_entities(&commit("confirmed-perry"), &old.id, &a.id, &source.id)
        .unwrap();
    assert_eq!(resolve("from-old-name", "Perry", None, ""), a);
    assert_eq!(resolve("from-old-id", "Perry", None, &old.id), a);
}

#[test]
fn an_unbound_email_cannot_claim_a_namesakes_page() {
    let s = store();
    let owner = person(&s, "owner-mail-test", "Me");
    let source = event(&s, "email-observation", BASE);
    let name = "Ari Finch";
    let address = "ari@example.test";
    let resolve = |tag: &str, email: Option<&str>, saved: &str| {
        s.resolve_person(
            &commit(tag),
            name,
            email,
            (&owner.id, false),
            Some(arca_brain::MeetingPerson {
                saved: Some(saved),
                row: "participant",
                event: &source.id,
                at: BASE,
            }),
        )
        .unwrap()
    };
    let name_only = resolve("chat", None, "");
    let email_page = resolve("calendar", Some(address), "");
    assert_ne!(name_only, email_page);
    assert!(s.list_aliases(&name_only.id).unwrap().is_empty());
    let aliases = s.list_aliases(&email_page.id).unwrap();
    assert_eq!(aliases.len(), 1);
    assert_eq!(aliases[0].lookup_key, address);
    assert!(!aliases[0].verified);
    assert_eq!(
        s.same_person_candidate(&name_only.id, &owner.id, &[])
            .unwrap(),
        Some(email_page.clone())
    );
    assert_eq!(resolve("chat-later", None, ""), name_only);
    assert_eq!(resolve("chat-again", None, ""), name_only);

    s.merge_entities(
        &commit("join-ari"),
        &email_page.id,
        &name_only.id,
        &source.id,
    )
    .unwrap();
    assert_eq!(
        resolve("calendar-joined", Some(address), &email_page.id),
        name_only
    );
    let join = s.latest_person_merge(&name_only.id).unwrap().unwrap();
    s.undo_person_merge(&commit("undo-ari"), &name_only.id, join)
        .unwrap();
    assert_eq!(s.list_aliases(&email_page.id).unwrap(), aliases);
    assert!(s.list_aliases(&name_only.id).unwrap().is_empty());
    assert_eq!(resolve("calendar-undone", Some(address), ""), email_page);
    assert_eq!(resolve("chat-undone", None, ""), name_only);
}

#[test]
fn document_questions_prioritize_matching_content_terms() {
    let s = store();
    let meeting = event(&s, "ranking-event", BASE);
    let spans = [
        ("decoy", "Did they file that? They said that they did."),
        (
            "answer",
            "The observatory team studied several designs before sharing the aurora report.",
        ),
    ];
    for (key, text) in spans {
        s.add_search_doc(
            &commit(&format!("ranking-{key}")),
            NewSearchDoc {
                event_id: meeting.id.clone(),
                span_key: key.into(),
                normalized_text: text.into(),
            },
        )
        .unwrap();
    }

    let hits = s
        .search_documents("Did they share that aurora report?")
        .unwrap();
    assert_eq!(hits[0].span_key, "answer");
    assert_eq!(s.search_documents("they").unwrap()[0].span_key, "decoy");
}

#[test]
fn short_hangul_terms_rank_documents_by_coverage() {
    let s = store();
    let meeting = event(&s, "short-hangul-event", BASE);
    for (span, text) in [
        ("name", "다온"),
        ("topic", "회의"),
        ("both", "회의 일정 담당은 다온"),
    ] {
        s.add_search_doc(
            &commit(&format!("short-hangul-{span}")),
            NewSearchDoc {
                event_id: meeting.id.clone(),
                span_key: span.into(),
                normalized_text: text.into(),
            },
        )
        .unwrap();
    }

    let hits = s.search_documents("다온이 회의를").unwrap();
    let spans: Vec<_> = hits.iter().map(|hit| hit.span_key.as_str()).collect();
    assert_eq!(spans, ["both", "name", "topic"]);
}

#[test]
fn short_hangul_gets_coverage_in_a_mixed_query() {
    let s = store();
    let meeting = event(&s, "mixed-hangul-event", BASE);
    for (span, text) in [
        ("decoy", "QA staging"),
        ("both", "누리가 인수인계한 서비스의 staging"),
        ("unrelated", "QA"),
    ] {
        s.add_search_doc(
            &commit(&format!("mixed-hangul-{span}")),
            NewSearchDoc {
                event_id: meeting.id.clone(),
                span_key: span.into(),
                normalized_text: text.into(),
            },
        )
        .unwrap();
    }

    let hits = s.search_documents("누리의 staging QA").unwrap();
    let spans: Vec<_> = hits.iter().map(|hit| hit.span_key.as_str()).collect();
    assert_eq!(spans, ["both", "decoy"]);
}

#[path = "same_person/mod.rs"]
mod same_person;

#[test]
fn completion_evidence_rolls_back_when_its_search_document_cannot_be_written() {
    let s = store();
    let owner = person(&s, "p-owner", "Owner");
    let other = person(&s, "p-other", "Robin");
    let source = event(&s, "completion-source", BASE);
    let p = open_promise(
        &s,
        "completion",
        &owner.id,
        &other.id,
        "Send draft",
        &source.id,
        None,
    );
    let evidence = NewEvent {
        channel: EventChannel::User,
        source_account: "test".into(),
        source_object: p.id.clone(),
        source_revision: "1".into(),
        segment_key: "done".into(),
        thread_key: None,
        occurred_at: BASE,
        trust: EventTrust::Derived,
        source_ref: json!({"promiseId": p.id}),
        content_hash: "completion evidence".into(),
    };
    let before = s.current_seq().unwrap();
    let result = s.complete_promise(
        &commit("finish-draft"),
        &p.id,
        p.seq,
        false,
        (evidence, String::new()),
    );
    assert!(result.is_err());
    assert_eq!(s.current_seq().unwrap(), before);
    assert_eq!(s.promise_history(&p.id).unwrap().len(), 1);
}

#[test]
fn voice_ownership_writes_replay_after_a_promise_is_closed() {
    let s = store();
    let owner = person(&s, "p-owner", "Owner");
    let other = person(&s, "p-other", "Robin");
    let voice = person(&s, "p-voice", "Quinn");
    let source = event(&s, "voice-source", BASE);
    let p = open_promise(
        &s,
        "voice",
        &owner.id,
        &other.id,
        "Send draft",
        &source.id,
        None,
    );
    let changed = commit("change-voice");
    let reopened = commit("reopen-voice");
    s.change_voice_promisor(&changed, &p.id, &voice.id, None)
        .unwrap();
    s.reopen_promise_owner_review(&reopened, &p.id, &owner.id, "Unclear voice")
        .unwrap();
    s.discard_promise(&commit("drop-voice"), &p.id, p.seq)
        .unwrap();
    assert_eq!(
        s.change_voice_promisor(&changed, &p.id, &voice.id, None)
            .unwrap()
            .value
            .status,
        PromiseStatus::Discarded
    );
    s.reopen_promise_owner_review(&reopened, &p.id, &owner.id, "Unclear voice")
        .unwrap();
}

#[test]
fn a_revoked_encounter_is_not_live_namesake_evidence() {
    let s = store();
    let owner = person(&s, "p-owner", "Owner");
    let other = person(&s, "p-other", "Owner");
    let origin = s
        .record_event(
            &commit("origin"),
            NewEvent {
                channel: EventChannel::Recording,
                source_account: "local".into(),
                source_object: "meeting".into(),
                source_revision: "1".into(),
                segment_key: "record".into(),
                thread_key: None,
                occurred_at: BASE,
                trust: EventTrust::Direct,
                source_ref: json!({}),
                content_hash: "recording".into(),
            },
        )
        .unwrap()
        .value;
    s.link_event_entity(
        &commit("origin-link"),
        &origin.id,
        &other.id,
        EventRole::Mentioned,
    )
    .unwrap();
    let encounter = event(&s, "encounter", BASE);
    s.link_event_entity(
        &commit("encounter-link"),
        &encounter.id,
        &other.id,
        EventRole::Mentioned,
    )
    .unwrap();
    let competing = || {
        s.other_person_matches_name(
            &owner.id,
            |name| name == "Owner",
            |_, _, _, event, _| event == origin.id,
        )
        .unwrap()
    };
    assert!(competing());
    s.revoke_event(&commit("forget-encounter"), &encounter.id)
        .unwrap();
    assert!(!competing());
}
