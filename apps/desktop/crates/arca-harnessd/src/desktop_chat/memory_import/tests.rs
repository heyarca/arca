use super::*;

fn put(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

const PLAN: &str = "Pilot launch notes. Hana Kim from Example Studio leads the Pilot project. We decided to launch on Monday. I'll send Hana the estimate by 2026-12-05. More detail follows so this document is long enough to be read for people and projects by the model.";

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    imp: Arc<Importer>,
    memory: Arc<brain::Memory>,
}
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let memory = Arc::new(
        brain::Memory::open(
            &dir.path().join("brain.sqlite3"),
            dir.path().join("memory-thread"),
        )
        .unwrap(),
    );
    let imp = Arc::new(Importer::open(dir.path().join("memory-import")).unwrap());
    Fixture {
        home,
        imp,
        memory,
        _dir: dir,
    }
}
fn sources(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_owned()).collect()
}
/// A model that answers every document with the same reading, and counts the calls.
fn model(reply: &'static str, calls: Arc<std::sync::atomic::AtomicUsize>) -> Box<Ask> {
    Box::new(move |_prompt| {
        calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(reply.to_owned()) })
    })
}
const READING: &str = r#"{"people":[{"name":"Hana Kim","org":"Example Studio","role":"Design lead"}],"projects":[{"name":"Pilot","people":["Hana Kim"]}],
"promises":[{"from":"me","to":"Hana Kim","action":"Send the estimate","due":"2026-12-05","quote":"I'll send Hana the estimate by 2026-12-05."}],
"decisions":[{"key":"launch-day","text":"We decided to launch on Monday.","project":"Pilot","quote":"We decided to launch on Monday."}]}"#;

async fn go(f: &Fixture, ids: &[&str], ask: &Ask, cap: usize) {
    f.imp.running.store(true, Ordering::SeqCst);
    f.imp.cancel.store(false, Ordering::SeqCst);
    run(
        f.imp.clone(),
        f.home.clone(),
        f.memory.clone(),
        sources(ids),
        Vec::new(),
        ask,
        (Duration::ZERO, cap),
    )
    .await;
    f.imp.running.store(false, Ordering::SeqCst);
}

#[tokio::test]
async fn an_import_indexes_documents_then_reads_them_into_people_projects_and_decisions() {
    let f = fixture();
    put(&f.home, "Vault/Projects/Pilot.md", PLAN);
    put(
        &f.home,
        "Vault/.env",
        "SECRET=should-never-be-read-1234567890",
    );
    put(&f.home, "Vault/Passwords.md", PLAN);
    put(
        &f.home,
        ".arca/connections.json",
        &format!(r#"{{"obsidianPath":"{}"}}"#, f.home.join("Vault").display()),
    );
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 10).await;
    let s = f.imp.snapshot();
    assert_eq!(
        (s.state.as_str(), s.indexed, s.extracted, s.remaining),
        ("done", 1, 1, 0),
        "{s:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let index = f.memory.index_json().unwrap();
    let names: Vec<_> = index["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        names.contains(&"Hana Kim".into()) && names.contains(&"Pilot".into()),
        "{names:?}"
    );
    assert_eq!(
        index["decisions"][0]["value"],
        "We decided to launch on Monday."
    );
    assert_eq!(
        index["promises"][0]["action"], "Send the estimate",
        "a fresh document keeps its promises"
    );
    let hits = documents_json(&f.memory.store, "Pilot launch").unwrap();
    assert_eq!(hits["documents"][0]["title"], "Pilot");
    assert_eq!(hits["documents"][0]["source"], "obsidian");
    assert!(
        hits["documents"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("Pilot launch notes")
    );
    // Search splits queries into words, so ordinary notes can match "never"/"read"; what matters is
    // that nothing from the skipped .env file was indexed.
    let leaked = documents_json(&f.memory.store, "should-never-be-read-1234567890").unwrap();
    assert!(
        leaked["documents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| { !d.to_string().contains("1234567890") && d["title"] != ".env" }),
        "the .env file must never be indexed: {leaked}"
    );
}

#[tokio::test]
async fn importing_twice_changes_nothing_and_an_edited_file_replaces_its_old_revision() {
    let f = fixture();
    put(&f.home, "Vault/Pilot.md", PLAN);
    put(
        &f.home,
        ".arca/connections.json",
        &format!(r#"{{"obsidianPath":"{}"}}"#, f.home.join("Vault").display()),
    );
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 10).await;
    let events = |f: &Fixture| f.memory.store.search_documents("Pilot").unwrap().len();
    assert_eq!(events(&f), 1);
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 10).await;
    let s = f.imp.snapshot();
    assert_eq!((s.indexed, s.skipped, s.extracted), (0, 1, 0), "{s:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "no second model call for an unchanged file"
    );
    assert_eq!(events(&f), 1);
    put(&f.home, "Vault/Pilot.md", &PLAN.replace("Monday", "Friday"));
    // The modified time changes with the edit; make sure a fast test cannot reuse the old one.
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(f.home.join("Vault/Pilot.md"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 10).await;
    assert_eq!(f.imp.snapshot().indexed, 1);
    let hits = documents_json(&f.memory.store, "launch on").unwrap();
    let docs = hits["documents"].as_array().unwrap();
    assert_eq!(
        docs.len(),
        1,
        "the old revision no longer answers searches: {docs:?}"
    );
    assert!(docs[0]["snippet"].as_str().unwrap().contains("Friday"));
}

#[tokio::test]
async fn a_cancelled_run_keeps_its_progress_and_continue_reads_only_what_is_left() {
    let f = fixture();
    for i in 0..4 {
        put(
            &f.home,
            &format!("Vault/n{i}.md"),
            &format!("{PLAN} note {i}"),
        );
    }
    put(
        &f.home,
        ".arca/connections.json",
        &format!(r#"{{"obsidianPath":"{}"}}"#, f.home.join("Vault").display()),
    );
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    // Stop after the second document: the model call itself raises the cancel flag.
    let (imp, seen) = (f.imp.clone(), calls.clone());
    let stopper: Box<Ask> = Box::new(move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 1 {
            imp.cancel.store(true, Ordering::SeqCst);
        }
        Box::pin(async { Ok(READING.to_owned()) })
    });
    go(&f, &["obsidian"], &*stopper, 10).await;
    let s = f.imp.snapshot();
    assert_eq!(
        (s.state.as_str(), s.indexed, s.extracted, s.remaining),
        ("canceled", 4, 2, 2),
        "{s:?}"
    );
    // Quitting and reopening shows a run that is waiting, never one that restarts by itself.
    let reopened = Importer::open(f.imp.dir.clone()).unwrap();
    assert_eq!(
        (
            reopened.snapshot().state.as_str(),
            reopened.snapshot().remaining
        ),
        ("paused", 2)
    );
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 10).await;
    let s = f.imp.snapshot();
    assert_eq!(
        (s.state.as_str(), s.skipped, s.extracted, s.remaining),
        ("done", 4, 2, 0),
        "{s:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        4,
        "each document is read exactly once"
    );
}

#[tokio::test]
async fn the_cap_leaves_the_rest_for_continue_and_a_missing_ai_pauses_instead_of_failing_each_file()
{
    let f = fixture();
    for i in 0..3 {
        put(
            &f.home,
            &format!("Vault/n{i}.md"),
            &format!("{PLAN} note {i}"),
        );
    }
    put(
        &f.home,
        ".arca/connections.json",
        &format!(r#"{{"obsidianPath":"{}"}}"#, f.home.join("Vault").display()),
    );
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    go(&f, &["obsidian"], &*model(READING, calls.clone()), 2).await;
    let s = f.imp.snapshot();
    assert_eq!(
        (s.state.as_str(), s.extracted, s.remaining),
        ("done", 2, 1),
        "{s:?}"
    );
    let down: Box<Ask> = Box::new(|_| {
        Box::pin(async { Err("Select a signed-in subscription provider for this turn") })
    });
    go(&f, &["obsidian"], &*down, 10).await;
    let s = f.imp.snapshot();
    assert_eq!(
        (s.state.as_str(), s.error.as_deref(), s.remaining),
        ("paused", Some("ai"), 1),
        "{s:?}"
    );
}

#[tokio::test]
async fn apple_notes_import_through_the_reader_and_a_denial_is_reported_not_fatal() {
    let f = fixture();
    let fixture_file = f.home.join("notes.json");
    std::fs::write(
        &fixture_file,
        json!([{"id":"n1","name":"Trip plan","mtime":1_764_800_000_000i64,"text":PLAN}])
            .to_string(),
    )
    .unwrap();
    // SAFETY: tests in this module that set this variable run one after another in this process.
    let _guard = ENV.lock().await;
    unsafe { std::env::set_var("ARCA_NOTES_FIXTURE", &fixture_file) };
    go(&f, &["notes"], &*model(READING, Default::default()), 10).await;
    unsafe { std::env::remove_var("ARCA_NOTES_FIXTURE") };
    let s = f.imp.snapshot();
    assert_eq!((s.indexed, s.extracted), (1, 1), "{s:?}");
    assert_eq!(
        documents_json(&f.memory.store, "Trip plan").unwrap()["documents"][0]["source"],
        "notes"
    );
}
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn old_documents_lose_their_promises_but_keep_people_and_decisions() {
    let now = 1_800_000_000_000i64;
    let fresh = reading(READING, now - 86_400_000, now).unwrap();
    let old = reading(READING, now - 200 * 86_400_000, now).unwrap();
    let m = brain::Memory::open(
        &tempfile::tempdir().unwrap().path().join("b.sqlite3"),
        PathBuf::from("/x/memory-thread"),
    )
    .unwrap();
    let (e1, b1) = m.ingest_turn("t", "m1", PLAN, "ok", now).unwrap();
    m.apply(&e1, &b1, old).unwrap();
    assert_eq!(
        m.index_json().unwrap()["promises"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        m.index_json().unwrap()["decisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (e2, b2) = m.ingest_turn("t", "m2", PLAN, "ok", now).unwrap();
    m.apply(&e2, &b2, fresh).unwrap();
    assert_eq!(
        m.index_json().unwrap()["promises"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(reading("no json here", now, now).is_none());
}

#[test]
fn the_reading_prompt_carries_the_document_and_the_known_names_but_stops_at_the_cap() {
    let m = brain::Memory::open(
        &tempfile::tempdir().unwrap().path().join("b.sqlite3"),
        PathBuf::from("/x/memory-thread"),
    )
    .unwrap();
    let (e, b) = m.ingest_turn("t", "m1", "Hana Kim", "ok", 1).unwrap();
    m.apply(
        &e,
        &b,
        brain::parse_extraction(r#"{"people":[{"name":"Hana Kim"}]}"#).unwrap(),
    )
    .unwrap();
    let p = prompt(
        &m,
        "agents",
        "Claude · CLAUDE",
        &"x".repeat(EXTRACT_CHARS * 2),
    )
    .unwrap();
    assert!(
        p.contains("Hana Kim") && p.contains("Claude · CLAUDE") && p.contains("AI coding agent")
    );
    assert!(p.len() < EXTRACT_CHARS + 4000);
}

#[test]
fn the_reading_prompt_lists_only_decisions_with_a_key_to_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let m = brain::Memory::open(
        &dir.path().join("b.sqlite3"),
        PathBuf::from("/x/memory-thread"),
    )
    .unwrap();
    let (event, _) = m.ingest_turn("t", "m1", PLAN, "ok", 1).unwrap();
    // A meeting's decision is numbered under its own event; the chat's has a topic.
    for slot in [
        "meeting-event/decision/0".to_owned(),
        format!("{}\u{1f}decision\u{1f}launch-day", m.owner),
    ] {
        m.store
            .add_claim(
                &arca_brain::Commit::new("test", slot.clone(), "hash"),
                &m.owner,
                arca_brain::NewClaim {
                    slot_key: slot,
                    predicate: arca_brain::ClaimPredicate::Decision,
                    object_entity_id: None,
                    value: Some(json!({"text": "We decided."})),
                    valid_from: Some(1),
                    confidence: 0.7,
                    provenance: arca_brain::Provenance::Ai,
                    source_event_id: event.clone(),
                    evidence: vec![arca_brain::ClaimEvidenceInput {
                        event_id: event.clone(),
                        span: arca_brain::SourceSpan::Record,
                        polarity: arca_brain::EvidencePolarity::Supports,
                        extractor_version: "test".into(),
                    }],
                },
            )
            .unwrap();
    }
    let p = prompt(&m, "agents", "Plan", PLAN).unwrap();
    assert!(p.contains(r#"Known decisions: [{"key":"launch-day"}]"#));
}

#[test]
fn a_request_from_the_phone_relay_is_refused_before_anything_is_read() {
    let phone: Phone = Some(axum::Extension(super::super::idle::FromPhone));
    let refused = mac_only(&phone).expect("refused");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(mac_only(&None).is_none());
}

#[test]
fn notes_shorter_than_a_sentence_are_searchable_but_not_sent_to_the_model() {
    let f = fixture();
    let row = |key: &str, chars: i64| Row {
        key: key.into(),
        source: "notes".into(),
        event: "e".into(),
        rev: "1".into(),
        hash: "h".into(),
        mtime: 1,
        chars,
        extracted: false,
        title: key.into(),
    };
    f.imp.ledger.put(&row("short", 30)).unwrap();
    f.imp
        .ledger
        .put(&row("long", ledger::MIN_EXTRACT_CHARS))
        .unwrap();
    let pending: Vec<_> = f
        .imp
        .ledger
        .pending(&sources(&["notes"]), 10)
        .into_iter()
        .map(|r| r.key)
        .collect();
    assert_eq!(pending, ["long"]);
    assert_eq!(f.imp.ledger.counts(&sources(&["notes"])), (2, 1));
}
