//! Settings, their move from the old switch, and the event queue.
use super::super::events::{ArcaMessage, EventKind, Told};
use super::super::schedule::Language;
use super::*;
use serde_json::json;

struct Db {
    dir: tempfile::TempDir,
    store: Store,
}

fn open() -> Db {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("b.sqlite3")).unwrap();
    Db { dir, store }
}

/// The file as an earlier version left it: these settings, and these audited changes.
fn earlier(settings: Value, audited: &[Value]) -> (i64, BriefingSettings) {
    let db = open();
    db.store
        .conn
        .execute_batch("PRAGMA user_version = 0")
        .unwrap();
    db.store
        .conn
        .execute(
            "INSERT INTO briefing_settings (singleton, revision, json, updated_at) VALUES (1, 3, ?1, 0)",
            [settings.to_string()],
        )
        .unwrap();
    for fields in audited {
        db.store
            .conn
            .execute(
                "INSERT INTO briefing_audit (at, revision, fields) VALUES (0, 1, ?1)",
                [fields.to_string()],
            )
            .unwrap();
    }
    let path = db.dir.path().join("b.sqlite3");
    drop(db.store);
    let read = Store::open(&path).unwrap().read_settings(0).unwrap();
    // Opening it again changes nothing more.
    let again = Store::open(&path).unwrap().read_settings(0).unwrap();
    assert_eq!(read, again);
    read
}

fn old(enabled: bool) -> Value {
    json!({"enabled":enabled,"consentToModelProcessing":enabled,"language":"en","timezone":"UTC","morningTime":"09:15"})
}

#[test]
fn an_off_nobody_chose_turns_on_and_a_chosen_off_stays() {
    let (_, fresh) = open().store.read_settings(0).unwrap();
    assert!(fresh.enabled, "a new profile starts on");
    // Saved with another field changed; the switch itself was never touched.
    let (revision, untouched) = earlier(old(false), &[json!(["morningTime"])]);
    assert!(untouched.enabled);
    assert_eq!((revision, untouched.morning_time.as_str()), (3, "09:15"));
    // They turned it on once and off again, or took their consent back.
    for fields in [json!(["enabled"]), json!(["consentToModelProcessing"])] {
        let (_, off) = earlier(old(false), &[fields]);
        assert!(!off.enabled);
    }
    let (_, on) = earlier(old(true), &[json!(["enabled", "consentToModelProcessing"])]);
    assert!(on.enabled);
}

#[test]
fn an_old_default_zone_and_language_follow_the_mac_and_the_chat() {
    let (_, moved) = earlier(old(true), &[json!(["enabled"])]);
    assert_eq!((moved.timezone.as_str(), moved.language), ("", None));
    let (_, kept) = earlier(old(true), &[json!(["enabled", "timezone", "language"])]);
    assert_eq!(
        (kept.timezone.as_str(), kept.language),
        ("UTC", Some(Language::En))
    );
}

#[test]
fn unreadable_settings_are_repaired_without_turning_an_off_on() {
    for (audited, on) in [(json!(["morningTime"]), true), (json!(["enabled"]), false)] {
        let mut db = open();
        let conn = &db.store.conn;
        conn.execute_batch("INSERT INTO briefing_settings VALUES (1, 4, '{\"enabled\":7}', 0)")
            .unwrap();
        conn.execute(
            "INSERT INTO briefing_audit (at, revision, fields) VALUES (0, 1, ?1)",
            [audited.to_string()],
        )
        .unwrap();
        let (revision, settings) = db.store.read_settings(0).unwrap();
        assert_eq!((revision, settings.enabled), (4, on));
        let last = db.store.audit_rows().unwrap().pop().unwrap();
        assert_eq!(last.fields, ["repaired"]);
    }
}

#[test]
fn a_stale_or_invalid_write_changes_nothing() {
    let mut db = open();
    let mut next = BriefingSettings {
        interests: "design".into(),
        ..Default::default()
    };
    let (revision, changed) = db.store.write_settings(0, &next, 1).unwrap();
    assert_eq!((revision, changed), (1, vec!["interests".to_owned()]));
    let stale = db.store.write_settings(0, &next, 2);
    assert!(matches!(stale, Err(SettingsWriteError::Conflict)));
    next.quiet_start = "25:00".into();
    let invalid = db.store.write_settings(1, &next, 2);
    assert!(matches!(invalid, Err(SettingsWriteError::Invalid(_))));
    assert_eq!(db.store.read_settings(0).unwrap().0, 1);
}

fn message(id: &str, at: i64) -> ArcaMessage {
    ArcaMessage {
        id: id.into(),
        thread: "main".into(),
        reasons: "[]".into(),
        markdown: "안녕하세요".into(),
        created_at: at,
        carried_by: None,
    }
}

#[test]
fn a_message_and_its_events_settle_together_or_not_at_all() {
    let mut db = open();
    let store = &mut db.store;
    assert!(store.add_event("a", EventKind::Recording, "1", 10).unwrap());
    assert!(!store.add_event("a", EventKind::Recording, "1", 11).unwrap());
    assert!(store.add_event("b", EventKind::Task, "2", 12).unwrap());
    let told = Told {
        deadlines: vec![("p".into(), "at:1".into())],
        signals: vec![("q".into(), "fade:2".into())],
        content: vec!["print".into()],
    };
    let both = ["a".to_owned(), "b".to_owned()];
    // One of them was told meanwhile: nothing of this message may stay.
    store.end_events(&both[1..], "quiet", "quiet", 13).unwrap();
    assert!(!store.say(&message("m1", 14), &both, &told).unwrap());
    assert!(store.arca_messages("main").unwrap().is_empty());
    assert_eq!(store.waiting_events(20).unwrap().len(), 1);
    assert!(!store.dedup_seen("p", "at:1").unwrap());
    assert!(!store.dedup_seen("q", "fade:2").unwrap());

    assert!(store.say(&message("m1", 14), &both[..1], &told).unwrap());
    assert!(!store.say(&message("m1", 15), &both[..1], &told).unwrap());
    assert_eq!(store.arca_messages("main").unwrap().len(), 1);
    assert!(store.dedup_seen("p", "at:1").unwrap());
    assert_eq!(store.told_at("q", "fade:2").unwrap(), Some(14));
    assert!(
        !store.dedup_seen("p", "at:2").unwrap(),
        "a new date is news"
    );
    assert_eq!(
        store
            .content_seen(&["print".into(), "x".into()])
            .unwrap()
            .len(),
        1
    );
    let event = store.event("a").unwrap().unwrap();
    assert_eq!(
        (event.status.as_str(), event.message_id.as_deref()),
        ("said", Some("m1"))
    );
}

#[test]
fn tries_and_pauses_are_kept_for_waiting_events_only() {
    let mut db = open();
    let store = &mut db.store;
    let id = ["a".to_owned()];
    store
        .add_event("a", EventKind::Morning, "2026-12-22", 0)
        .unwrap();
    store.count_try(&id).unwrap();
    store.count_try(&id).unwrap();
    store.give_back(&id).unwrap();
    store.retry_events(&id, "overloaded", 100).unwrap();
    assert!(store.waiting_events(99).unwrap().is_empty());
    let waiting = &store.waiting_events(100).unwrap()[0];
    assert_eq!(
        (waiting.attempts, waiting.reason.as_deref()),
        (1, Some("overloaded"))
    );
    store.end_events(&id, "quiet", "quiet", 200).unwrap();
    store.end_events(&id, "dropped", "late", 300).unwrap();
    assert_eq!(store.event("a").unwrap().unwrap().status, "quiet");
    assert_eq!(store.last_morning().unwrap(), Some(200));
    assert_eq!(store.baseline(5).unwrap(), 5);
    assert_eq!(store.baseline(900).unwrap(), 5, "the first start counts");
}

#[test]
fn quiet_hours_cross_midnight_in_the_chosen_zone() {
    let settings = BriefingSettings {
        timezone: "Asia/Seoul".into(),
        ..Default::default()
    };
    let at = |iso: &str| schedule::parse_iso(iso).unwrap();
    assert!(quiet_now(&settings, at("2026-12-22T13:00:00Z")).unwrap());
    assert!(quiet_now(&settings, at("2026-12-22T21:59:00Z")).unwrap());
    assert!(!quiet_now(&settings, at("2026-12-22T22:00:00Z")).unwrap());
    assert!(!quiet_now(&settings, at("2026-12-22T12:59:00Z")).unwrap());
}
