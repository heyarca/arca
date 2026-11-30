//! Integration tests for the Brain store. In-memory SQLite and synthetic
//! data only.

use arca_brain::{
    AliasKind, BrainStore, ClaimCorrection, ClaimPredicate, Commit, DAY_MS, Entity, EntityKind,
    Event, EventChannel, EventRole, EventTrust, GestureInput, NewAlias, NewClaim, NewEvent,
    NewPromise, PromiseStatus, SearchResults, SignalDirection, SignalInput,
    TEMPERATURE_WINDOW_DAYS, WriteOutcome,
};
use serde_json::json;

/// Fixed synthetic epoch: 2023-11-14T22:13:20Z.
const BASE: i64 = 1_700_000_000_000;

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

#[allow(clippy::too_many_arguments)] // test helper over a synthetic corpus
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
            source_event_id: source_event_id.to_string(),
        },
    )
    .unwrap()
    .value
}

#[test]
fn bundled_sqlite_supports_the_documented_features() {
    let s = store();
    assert_eq!(s.schema_version().unwrap(), 1);
    // The schema needs STRICT tables, json_valid, and the FTS5 trigram
    // tokenizer; probe the bundled engine directly so a downgrade fails
    // loudly here instead of as a confusing store error.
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
fn entity_alias_claim_dossier_roundtrip() {
    let s = store();
    let acme = s
        .create_entity(&commit("org-1"), EntityKind::Org, "Acme Corp")
        .unwrap()
        .value;
    let jane = person(&s, "p-1", "Jane Doe");
    let owner = person(&s, "p-2", "Owner");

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
                source_event_id: meeting.id.clone(),
            },
        )
        .unwrap()
        .value;

    let promise = s
        .add_promise(
            &commit("pr-1"),
            NewPromise {
                creditor_id: owner.id.clone(),
                debtor_id: jane.id.clone(),
                description: "Send the proposal".to_string(),
                due_date: Some(BASE + 3 * DAY_MS),
                evidence_event_id: None,
            },
        )
        .unwrap()
        .value;

    s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: jane.id.clone(),
        direction: SignalDirection::Give,
        weight: 2,
        occurred_at: BASE,
        source_ref: json!({ "kind": "intro" }),
    })
    .unwrap();

    let dossier = s.get_dossier_as_of(&jane.id, BASE + DAY_MS).unwrap();
    assert_eq!(dossier.entity, jane);
    assert_eq!(dossier.facts.len(), 2);
    assert_eq!(dossier.facts[0].slot_key, "jane.role");
    assert_eq!(dossier.facts[0].value, Some(json!("CTO")));
    assert_eq!(dossier.facts[1].predicate, ClaimPredicate::WorksAt);
    assert_eq!(dossier.open_promises_as_debtor, vec![promise]);
    assert!(dossier.open_promises_as_creditor.is_empty());
    assert_eq!(dossier.recent_signals.len(), 1);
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
    let e2 = event(&s, "ev-2", BASE + DAY_MS);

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

    let t2 = BASE + 10 * DAY_MS;
    let b = s
        .supersede_claim(
            &commit("cl-2"),
            &a.id,
            ClaimCorrection {
                object_entity_id: None,
                value: Some(json!("VP Engineering")),
                valid_from: Some(t2),
                confidence: 1.0,
                source_event_id: e2.id.clone(),
            },
        )
        .unwrap();
    assert!(!b.existed);
    let known_after = b.value.recorded_from;
    assert!(known_after > known_before);

    let history = s.claims_for_subject(&jane.id).unwrap();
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
    assert_eq!(history[1].recorded_to, None);
    assert_eq!(history[2].id, b.value.id);
    assert_eq!(history[2].valid_from, t2);
    assert_eq!(history[2].recorded_to, None);

    // What the engine knew before the correction arrived.
    let before = s
        .claims_as_of(&jane.id, BASE + DAY_MS, known_before)
        .unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].value, Some(json!("Engineer")));

    // After the correction: the old value is still known for its real interval.
    let mid = s
        .claims_as_of(&jane.id, BASE + DAY_MS, known_after)
        .unwrap();
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].value, Some(json!("Engineer")));
    assert_eq!(mid[0].valid_to, Some(t2));

    // And the new value applies from its effective date.
    let after = s.claims_as_of(&jane.id, t2 + DAY_MS, known_after).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].value, Some(json!("VP Engineering")));

    // Before the correction arrived, the far future was believed open-ended.
    let old_belief = s.claims_as_of(&jane.id, t2 + DAY_MS, known_before).unwrap();
    assert_eq!(old_belief.len(), 1);
    assert_eq!(old_belief[0].value, Some(json!("Engineer")));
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

    // Same value and interval again: nothing new is written.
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
                source_event_id: e1.id.clone(),
            },
        )
        .unwrap();
    assert!(again.existed);
    assert_eq!(again.value.id, first.id);

    // A different value with the same start: the old row closes and points
    // at the new one, with no degenerate correction copy.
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
    let closed = s.claims_for_subject(&jane.id).unwrap();
    assert_eq!(closed.len(), 2);
    assert_eq!(
        closed[0].id, first.id,
        "history keeps the superseded generation"
    );
    assert_eq!(closed[0].recorded_to, Some(second.recorded_from));
    assert_eq!(closed[0].superseded_by, Some(second.id.clone()));
    assert_eq!(closed[1].id, second.id);
    let current = s
        .claims_as_of(&jane.id, BASE + DAY_MS, second.recorded_from)
        .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].value, Some(json!("CTO")));

    // A future-dated replacement splits the slot and preserves the old value
    // for the interval it really covered.
    let t3 = BASE + 30 * DAY_MS;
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
    let history = s.claims_for_subject(&jane.id).unwrap();
    assert_eq!(history.len(), 4); // first, second, correction of second, third
    let correction = history
        .iter()
        .find(|c| c.valid_to == Some(t3))
        .expect("correction copy");
    assert_eq!(correction.value, Some(json!("CTO")));
    let mid = s
        .claims_as_of(&jane.id, BASE + DAY_MS, third.recorded_from)
        .unwrap();
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].value, Some(json!("CTO")));
    let late = s
        .claims_as_of(&jane.id, t3 + DAY_MS, third.recorded_from)
        .unwrap();
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].value, Some(json!("Advisor")));
}

#[test]
fn promise_lifecycle_and_terminal_states() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let jane = person(&s, "p-2", "Jane Doe");
    let evidence = event(&s, "ev-1", BASE);

    let promise = s
        .add_promise(
            &commit("pr-1"),
            NewPromise {
                creditor_id: owner.id.clone(),
                debtor_id: jane.id.clone(),
                description: "Send the proposal".to_string(),
                due_date: Some(BASE + 3 * DAY_MS),
                evidence_event_id: None,
            },
        )
        .unwrap();
    assert!(!promise.existed);
    assert_eq!(promise.value.status, PromiseStatus::Pending);

    // done without evidence is rejected
    let missing = s
        .update_promise_status(&promise.value.id, PromiseStatus::Done, None)
        .unwrap_err();
    assert!(missing.to_string().contains("evidence"), "{missing}");

    let done = s
        .update_promise_status(&promise.value.id, PromiseStatus::Done, Some(&evidence.id))
        .unwrap();
    assert_eq!(done.status, PromiseStatus::Done);
    assert_eq!(done.evidence_event_id, Some(evidence.id.clone()));

    let terminal = s
        .update_promise_status(&promise.value.id, PromiseStatus::Canceled, None)
        .unwrap_err();
    assert!(terminal.to_string().contains("already done"), "{terminal}");

    let second = s
        .add_promise(
            &commit("pr-2"),
            NewPromise {
                creditor_id: jane.id.clone(),
                debtor_id: owner.id.clone(),
                description: "Review the draft".to_string(),
                due_date: None,
                evidence_event_id: None,
            },
        )
        .unwrap()
        .value;

    // self-promises are rejected
    let self_promise = s.add_promise(
        &commit("pr-3"),
        NewPromise {
            creditor_id: jane.id.clone(),
            debtor_id: jane.id.clone(),
            description: "impossible".to_string(),
            due_date: None,
            evidence_event_id: None,
        },
    );
    assert!(self_promise.is_err());

    let ledger = s.list_promises(None).unwrap();
    assert_eq!(ledger.len(), 2);
    assert_eq!(
        ledger[0].status,
        PromiseStatus::Pending,
        "pending rows sort first"
    );
    let owned = s.list_promises(Some(&owner.id)).unwrap();
    assert_eq!(
        owned.len(),
        2,
        "owner is creditor of one and debtor of the other"
    );

    let dossier = s.get_dossier(&owner.id).unwrap();
    assert_eq!(
        dossier.open_promises_as_creditor.len(),
        0,
        "the owner's received promise is already done"
    );
    assert_eq!(dossier.open_promises_as_debtor.len(), 1);
    assert_eq!(dossier.open_promises_as_debtor[0].id, second.id);

    let canceled = s
        .update_promise_status(&second.id, PromiseStatus::Canceled, None)
        .unwrap();
    assert_eq!(canceled.status, PromiseStatus::Canceled);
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
fn revocation_hides_events_and_their_claims() {
    let s = store();
    let jane = person(&s, "p-1", "Jane Doe");
    let meeting = event(&s, "ev-1", BASE);
    fact_claim(
        &s,
        "cl-1",
        &jane.id,
        "jane.role",
        ClaimPredicate::Role,
        json!("Engineer"),
        BASE,
        &meeting.id,
    );
    s.link_event_entity(&commit("link-1"), &meeting.id, &jane.id, EventRole::Speaker)
        .unwrap();

    let dossier = s.get_dossier_as_of(&jane.id, BASE + DAY_MS).unwrap();
    assert_eq!(dossier.facts.len(), 1);
    assert_eq!(dossier.recent_events.len(), 1);

    let revoked = s.revoke_event(&commit("rv-1"), &meeting.id).unwrap();
    assert!(!revoked.existed);
    assert!(s.event_is_revoked(&meeting.id).unwrap());
    let replay = s.revoke_event(&commit("rv-1"), &meeting.id).unwrap();
    assert!(replay.existed);

    let hidden = s.get_dossier_as_of(&jane.id, BASE + DAY_MS).unwrap();
    assert!(
        hidden.facts.is_empty(),
        "claims sourced from a revoked event disappear"
    );
    assert!(hidden.recent_events.is_empty());

    let search_after = s.search("Engineer").unwrap();
    assert!(search_after.claims.is_empty());

    // The as-of read applies revocations too, at every point in time.
    let seq = s.claims_for_subject(&jane.id).unwrap()[0].recorded_from;
    assert!(
        s.claims_as_of(&jane.id, BASE + DAY_MS, seq)
            .unwrap()
            .is_empty()
    );

    let missing = s.revoke_event(&commit("rv-2"), "no-such-event");
    assert!(missing.is_err());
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
fn gesture_receipt_dedup_and_conflict() {
    let s = store();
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
        memory_ref: Some("event-1".to_string()),
        run_id: None,
    };

    let first: WriteOutcome<arca_brain::GestureReceipt> =
        s.add_gesture_receipt(input.clone()).unwrap();
    assert!(!first.existed);

    let replay = s.add_gesture_receipt(input.clone()).unwrap();
    assert!(replay.existed);
    assert_eq!(replay.value.gesture_id, first.value.gesture_id);

    let mut conflicting = input.clone();
    conflicting.request_hash = "other-body".to_string();
    let conflict = s.add_gesture_receipt(conflicting);
    assert!(conflict.is_err());

    // Same command from another origin is a separate receipt.
    let mut other_origin = input.clone();
    other_origin.origin = "ios".to_string();
    let second = s.add_gesture_receipt(other_origin).unwrap();
    assert!(!second.existed);
    assert_ne!(second.value.gesture_id, first.value.gesture_id);

    let fetched = s.get_gesture_receipt(&first.value.gesture_id).unwrap();
    assert_eq!(fetched, first.value);
    assert!(s.get_gesture_receipt("missing").is_err());

    let blank = s.add_gesture_receipt(GestureInput {
        action: String::new(),
        ..input
    });
    assert!(blank.is_err());
}

#[test]
fn merge_entities_moves_the_graph_and_cancels_cross_promises() {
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
            source_event_id: meeting.id.clone(),
        },
    )
    .unwrap();

    s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: alice.id.clone(),
        direction: SignalDirection::Give,
        weight: 2,
        occurred_at: BASE,
        source_ref: json!({ "kind": "intro" }),
    })
    .unwrap();
    s.add_signal(SignalInput {
        viewer_id: alice.id.clone(),
        person_id: bob.id.clone(),
        direction: SignalDirection::Take,
        weight: 1,
        occurred_at: BASE,
        source_ref: json!({ "kind": "review" }),
    })
    .unwrap();

    let cross = s
        .add_promise(
            &commit("pr-1"),
            NewPromise {
                creditor_id: alice.id.clone(),
                debtor_id: bob.id.clone(),
                description: "Cross promise".to_string(),
                due_date: None,
                evidence_event_id: None,
            },
        )
        .unwrap()
        .value;
    let to_owner = s
        .add_promise(
            &commit("pr-2"),
            NewPromise {
                creditor_id: owner.id.clone(),
                debtor_id: alice.id.clone(),
                description: "Alice owes the owner".to_string(),
                due_date: None,
                evidence_event_id: None,
            },
        )
        .unwrap()
        .value;

    s.link_event_entity(
        &commit("link-1"),
        &meeting.id,
        &alice.id,
        EventRole::Attendee,
    )
    .unwrap();

    // Merging into an entity that itself was merged resolves to the survivor.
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

    let bob_claims = s.claims_for_subject(&bob.id).unwrap();
    assert_eq!(bob_claims.len(), 2, "claims follow the merge");

    let dossier = s.get_dossier_as_of(&bob.id, BASE + DAY_MS).unwrap();
    assert_eq!(dossier.facts.len(), 2);
    assert_eq!(dossier.recent_events.len(), 1);
    assert_eq!(dossier.recent_events[0].roles, vec![EventRole::Attendee]);
    assert_eq!(dossier.open_promises_as_debtor.len(), 1);
    assert_eq!(dossier.open_promises_as_debtor[0].id, to_owner.id);
    assert_eq!(
        dossier.recent_signals.len(),
        1,
        "signals between the sides were removed"
    );
    assert_eq!(dossier.recent_signals[0].viewer_id, owner.id);

    let ledger = s.list_promises(Some(&bob.id)).unwrap();
    let cross_status = ledger.iter().find(|p| p.id == cross.id).unwrap().status;
    assert_eq!(cross_status, PromiseStatus::Canceled);

    // Re-merging onto the same target replays; a different target conflicts.
    let replay = s
        .merge_entities(&commit("mg-1"), &alice.id, &bob.id, &meeting.id)
        .unwrap();
    assert!(replay.existed);
    let conflict = s.merge_entities(&commit("mg-2"), &alice.id, &carol.id, &meeting.id);
    assert!(conflict.is_err());

    let self_merge = s.merge_entities(&commit("mg-3"), &bob.id, &bob.id, &meeting.id);
    assert!(self_merge.is_err());

    // The merged name is no longer searchable; the survivor is.
    let search = s.search("Alice A").unwrap();
    assert!(search.entities.is_empty());
    let search_bob = s.search("Bob B").unwrap();
    assert_eq!(search_bob.entities.len(), 1);
}

#[test]
fn relationship_temperature_decay_and_insufficient_samples() {
    let s = store();
    let owner = person(&s, "p-1", "Owner");
    let jane = person(&s, "p-2", "Jane Doe");
    let sam = person(&s, "p-3", "Sam Lee");

    let signal = |viewer: &str,
                  person: &str,
                  direction: SignalDirection,
                  weight: i64,
                  at: i64,
                  tag: &str| {
        s.add_signal(SignalInput {
            viewer_id: viewer.to_string(),
            person_id: person.to_string(),
            direction,
            weight,
            occurred_at: at,
            source_ref: json!({ "tag": tag }),
        })
        .unwrap()
        .value
    };
    signal(
        &owner.id,
        &jane.id,
        SignalDirection::Take,
        3,
        BASE - 30 * DAY_MS,
        "s1",
    );
    signal(
        &owner.id,
        &jane.id,
        SignalDirection::Give,
        1,
        BASE - 10 * DAY_MS,
        "s2",
    );
    signal(
        &owner.id,
        &jane.id,
        SignalDirection::Give,
        1,
        BASE - 2 * DAY_MS,
        "s3",
    );
    signal(
        &owner.id,
        &jane.id,
        SignalDirection::Give,
        2,
        BASE - DAY_MS,
        "s4",
    );
    // Outside the 90-day window.
    signal(
        &owner.id,
        &jane.id,
        SignalDirection::Take,
        1,
        BASE - 200 * DAY_MS,
        "s5",
    );

    // Duplicate content deduplicates.
    let again = s
        .add_signal(SignalInput {
            viewer_id: owner.id.clone(),
            person_id: jane.id.clone(),
            direction: SignalDirection::Give,
            weight: 2,
            occurred_at: BASE - DAY_MS,
            source_ref: json!({ "tag": "s4" }),
        })
        .unwrap();
    assert!(again.existed);

    let temp = s
        .relationship_temperature_as_of(&owner.id, &jane.id, BASE)
        .unwrap();
    assert_eq!(temp.window_days, TEMPERATURE_WINDOW_DAYS);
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
    signal(
        &owner.id,
        &sam.id,
        SignalDirection::Give,
        3,
        BASE - DAY_MS,
        "s6",
    );
    let sparse = s
        .relationship_temperature_as_of(&owner.id, &sam.id, BASE)
        .unwrap();
    assert_eq!(sparse.samples, 1);
    assert_eq!(sparse.balance, None);

    let self_pair = s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: owner.id.clone(),
        direction: SignalDirection::Give,
        weight: 1,
        occurred_at: BASE,
        source_ref: json!({}),
    });
    assert!(self_pair.is_err());
    let bad_weight = s.add_signal(SignalInput {
        viewer_id: owner.id.clone(),
        person_id: sam.id.clone(),
        direction: SignalDirection::Give,
        weight: 5,
        occurred_at: BASE,
        source_ref: json!({}),
    });
    assert!(bad_weight.is_err());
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

    // Object predicate without an object.
    let missing_object = s.add_claim(
        &commit("cl-bad-1"),
        &jane.id,
        NewClaim {
            slot_key: "jane.works_at".to_string(),
            predicate: ClaimPredicate::WorksAt,
            object_entity_id: None,
            value: Some(json!("Acme")),
            valid_from: Some(BASE),
            confidence: 1.0,
            source_event_id: e1.id.clone(),
        },
    );
    assert!(missing_object.is_err());

    // Fact predicate with an object.
    let extra_object = s.add_claim(
        &commit("cl-bad-2"),
        &jane.id,
        NewClaim {
            slot_key: "jane.role".to_string(),
            predicate: ClaimPredicate::Role,
            object_entity_id: Some(acme.id.clone()),
            value: None,
            valid_from: Some(BASE),
            confidence: 1.0,
            source_event_id: e1.id.clone(),
        },
    );
    assert!(extra_object.is_err());

    // Confidence outside [0, 1].
    let bad_confidence = s.add_claim(
        &commit("cl-bad-3"),
        &jane.id,
        NewClaim {
            slot_key: "jane.role".to_string(),
            predicate: ClaimPredicate::Role,
            object_entity_id: None,
            value: Some(json!("CTO")),
            valid_from: Some(BASE),
            confidence: 1.5,
            source_event_id: e1.id.clone(),
        },
    );
    assert!(bad_confidence.is_err());

    // Unknown subject or source event.
    let missing_subject = s.add_claim(
        &commit("cl-bad-4"),
        "no-such-entity",
        NewClaim {
            slot_key: "x.role".to_string(),
            predicate: ClaimPredicate::Role,
            object_entity_id: None,
            value: Some(json!("CTO")),
            valid_from: Some(BASE),
            confidence: 1.0,
            source_event_id: e1.id.clone(),
        },
    );
    assert!(missing_subject.is_err());
    let missing_event = s.add_claim(
        &commit("cl-bad-5"),
        &jane.id,
        NewClaim {
            slot_key: "jane.role".to_string(),
            predicate: ClaimPredicate::Role,
            object_entity_id: None,
            value: Some(json!("CTO")),
            valid_from: Some(BASE),
            confidence: 1.0,
            source_event_id: "no-such-event".to_string(),
        },
    );
    assert!(missing_event.is_err());

    // Superseding an unknown claim is a not-found; a link dedups.
    let missing_claim = s.supersede_claim(
        &commit("cl-bad-6"),
        "no-such-claim",
        ClaimCorrection {
            object_entity_id: None,
            value: Some(json!("x")),
            valid_from: None,
            confidence: 1.0,
            source_event_id: e1.id.clone(),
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
        assert_eq!(s.schema_version().unwrap(), 1);
        jane_id = person(&s, "p-1", "Jane Doe").id;
    }
    let reopened = BrainStore::open(&path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 1);
    let jane = reopened.get_entity(&jane_id).unwrap();
    assert_eq!(jane.display_name, "Jane Doe");
    let search = reopened.search("Jane").unwrap();
    assert_eq!(search.entities.len(), 1, "FTS content survives a reopen");
    drop(reopened);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1, "schema version stamped on the file");
}
