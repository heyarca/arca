//! The evidence behind a message: small, current, and only what is theirs.
use super::super::fixture::{Fixture, NOW, codex, seoul};
use super::*;
use crate::desktop_chat::briefing::tests_support::{chat, promise};
use arca_brain::DueSpec;

fn saved(m: &Value) -> std::sync::Arc<Recording> {
    let dir = tempfile::tempdir().unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let folder = dir.path().join("meetings").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("meeting.json"), m.to_string()).unwrap();
    recordings::one(dir.path(), &id).unwrap()
}

#[test]
fn a_recording_brings_the_owners_items_with_the_date_the_ledger_has() {
    let tz = schedule::zone("Asia/Seoul").unwrap();
    let saved_as = |id: &str, open: bool, due: Option<&str>, theirs: bool| {
        let due = due.map(str::to_owned);
        (
            id.to_owned(),
            Saved {
                open,
                due,
                theirs,
                unclear: id == "moved",
                person: None,
            },
        )
    };
    let ledger = Ledger(HashMap::from([
        saved_as("moved", true, Some("2026-12-30"), false),
        saved_as("done", false, None, false),
        saved_as("filed", true, None, true),
    ]));
    let m = json!({"createdAt":NOW,"durationMs":1_490_000,"phase":"complete","notes":{"title":"견적 회의","tldr":"- 요약",
        "decisions":["하나"],"promises":[
        {"who":"민성","what":"견적서","due":"2026-12-24","receipt":"moved"},
        {"who":"민성","what":"끝낸 일","due":null,"receipt":"done"},
        {"who":"지현","what":"도면","due":null}]}});
    let of = |names: &[String]| recording(&saved(&m), names, &ledger, &tz, &[]);
    let mine = of(&["박민성".to_owned()]);
    assert_eq!(
        mine["unclearWhose"],
        json!([{"what":"견적서","due":"2026-12-30"}])
    );
    assert_eq!(
        mine["otherPeoplesToDos"],
        json!([{"what":"도면","due":null,"who":"지현"}])
    );
    assert_eq!(mine["minutes"], 25);
    // Until Arca knows their name, nobody's item is called theirs.
    let unknown = of(&[]);
    assert_eq!(unknown["theirToDos"], json!([]));
    assert_eq!(unknown["unclearWhose"], mine["unclearWhose"]);
    assert_eq!(mine["theirToDos"], json!([]));
    // One the ledger has as theirs is, whatever the recording calls them.
    let m = json!({"createdAt":NOW,"phase":"complete","notes":{"title":"회의","promises":[
        {"who":"Speaker 1","what":"초안","due":null,"receipt":"filed"}]}});
    let filed = recording(&saved(&m), &[], &ledger, &tz, &[]);
    assert_eq!(filed["theirToDos"][0]["what"], "초안");
}

#[test]
fn a_transcript_without_notes_brings_what_was_said() {
    let m = json!({"createdAt":NOW,"phase":"transcriptReady","segments":[
        {"startMs":0,"text":"시작할게요"},{"startMs":60_000,"text":"끝낼게요"}]});
    let data = recording(
        &saved(&m),
        &[],
        &Ledger(HashMap::new()),
        &TimeZone::UTC,
        &[],
    );
    assert_eq!(
        data["saidInIt"],
        json!(["[0:00] 시작할게요", "[1:00] 끝낼게요"])
    );
    assert!(data["event"].as_str().unwrap().contains("no notes yet"));
}

#[tokio::test]
async fn a_deadline_is_told_once_until_its_date_changes() {
    let f = Fixture::new(json!([codex()]));
    let at = |hour: i8| Some(DueSpec::At(seoul(22, hour, 0)));
    promise(&f.s.memory, None, "보고서", at(11), chat("보고"));
    promise(
        &f.s.memory,
        None,
        "날짜만",
        Some(DueSpec::LocalDate {
            date: "2026-12-22".into(),
            timezone: "Asia/Seoul".into(),
        }),
        chat("할 일"),
    );
    promise(&f.s.memory, Some("지현"), "도면", at(11), chat("도면"));
    promise(&f.s.memory, None, "언젠가", None, chat("언젠가"));
    let tz = schedule::zone("Asia/Seoul").unwrap();
    let names = vec!["박민성".to_owned()];
    let soon = |now: i64| {
        let open = records::commitments(&f.s.memory, &names, now).unwrap();
        let store = f.s.briefing.store.lock().unwrap();
        let due = due_soon(&open, &store, now, &tz);
        due.iter().map(|c| c.what.clone()).collect::<Vec<_>>()
    };
    assert_eq!(soon(NOW), ["보고서"]);
    assert_eq!(
        soon(seoul(22, 16, 0)),
        ["날짜만"],
        "a day without a time counts from four"
    );
    let open = records::commitments(&f.s.memory, &names, NOW).unwrap();
    let report = open.iter().find(|c| c.what == "보고서").unwrap();
    let mut told = Told::default();
    due_items(&[report, report], &tz, &mut told);
    assert_eq!(told.deadlines.len(), 1);
    let mut store = f.s.briefing.store.lock().unwrap();
    store.note_told(&told, "test", NOW).unwrap();
    drop(store);
    assert!(soon(NOW).is_empty());
}

#[test]
fn addresses_are_found_and_compared_without_the_sentence_around_them() {
    let data = json!({"a":["see https://a.example/x, or (http://b.example)."],"b":{"c":"https://c.example/"}});
    let mut links = BTreeSet::new();
    links_in(&data, &mut links);
    let found: Vec<&str> = links.iter().map(String::as_str).collect();
    assert_eq!(
        found,
        [
            "http://b.example",
            "https://a.example/x",
            "https://c.example"
        ]
    );
}

#[tokio::test]
async fn many_events_stay_small_and_a_deleted_recording_is_dropped() {
    let f = Fixture::new(json!([codex()]));
    let long = "길다 ".repeat(2_000);
    let mut events = vec![];
    for i in 0..12 {
        let more =
            json!({"notes":{"title":format!("회의 {i}"),"tldr":long,"decisions":[],"promises":[]}});
        let id = f.recording("", more);
        super::super::recording_finished(&f.s, id.parse().unwrap(), "notes");
        super::super::recording_finished(&f.s, id.parse().unwrap(), "transcript");
        if i == 0 {
            std::fs::remove_dir_all(f.dir.path().join("meetings").join(&id)).unwrap();
        }
    }
    events.extend(
        f.s.briefing
            .store
            .lock()
            .unwrap()
            .waiting_events(NOW)
            .unwrap(),
    );
    let settings = f.s.briefing.settings().unwrap().1;
    let news = gather(&f.s, &settings, &events, NOW)
        .await
        .map_err(|e| e.0)
        .unwrap();
    assert_eq!(
        news.data.len(),
        11,
        "its transcript and its notes are one piece of news"
    );
    assert_eq!(news.gone.len(), 2);
    assert!(json!(news.data).to_string().len() < 16_000);
}

#[tokio::test]
async fn open_or_unreadable_reviews_never_reach_morning_deadline_or_chat() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let p = promise(
        &f.s.memory,
        None,
        "Send paper",
        Some(DueSpec::At(NOW + HOUR)),
        json!({"meetingId":"sample"}),
    );
    f.s.memory
        .store
        .open_review(
            &brain::commit("review", &p.id),
            "promise_owner",
            &p.id,
            "one microphone",
        )
        .unwrap();
    let m = json!({"createdAt":NOW,"phase":"complete","notes":{"title":"Team review","promises":[{"who":"Me","what":"Send paper","receipt":p.id}]}});
    let recording_id = f.recording("Team review", m.clone());
    let thread = f.s.detail(&main).await.unwrap();
    for readable in [true, false] {
        if !readable {
            rusqlite::Connection::open(f.dir.path().join("brain.sqlite3"))
                .unwrap()
                .execute_batch("ALTER TABLE review_candidates RENAME TO unavailable")
                .unwrap();
        }
        let (open, ledger) = Ledger::read(&f.s.memory, &[], NOW, &TimeZone::UTC, &[]).unwrap();
        assert!(open.is_empty());
        {
            let store = f.s.briefing.store.lock().unwrap();
            assert!(due_today(&open, &store, NOW).is_empty());
            assert!(due_soon(&open, &store, NOW, &TimeZone::UTC).is_empty());
        }
        let evidence = recording(&saved(&m), &[], &ledger, &TimeZone::UTC, &[]);
        assert_eq!(evidence["theirToDos"], json!([]));
        assert_eq!(evidence["otherPeoplesToDos"], json!([]));
        assert_eq!(evidence["unclearWhose"][0]["what"], "Send paper");
        assert!(evidence["unclearWhose"][0].get("who").is_none());
        let text = super::super::context::context(&f.s, &main, "Team review", &thread)
            .await
            .lines
            .join("\n");
        assert!(text.contains(&recording_id));
        assert!(!text.contains("To do, Me") && !text.contains("- Send paper"));
        assert_eq!(
            f.s.memory.index_json().unwrap()["promises"][0]["unclearWhose"],
            true
        );
        assert_eq!(
            records::commitments(&f.s.memory, &[], NOW).is_ok(),
            readable
        );
    }
}

// Give the synthetic ledger's commit clock the same time as the movable loop clock.
fn changed_at(f: &Fixture, p: &arca_brain::Promise, at: i64) {
    let db = rusqlite::Connection::open(f.dir.path().join("brain.sqlite3")).unwrap();
    assert_eq!(
        db.execute("UPDATE commits SET recorded_at=? WHERE seq=?", [at, p.seq])
            .unwrap(),
        1
    );
}

fn person(f: &Fixture, name: &str) -> String {
    f.s.memory
        .store
        .create_entity(
            &brain::commit("person", &uuid::Uuid::new_v4().to_string()),
            arca_brain::EntityKind::Person,
            name,
        )
        .unwrap()
        .value
        .id
}

fn bind_email(f: &Fixture, id: &str, email: &str) {
    let store = &f.s.memory.store;
    let source = store
        .record_event(
            &brain::commit("participant-source", email),
            arca_brain::NewEvent {
                channel: arca_brain::EventChannel::Recording,
                source_account: "local".into(),
                source_object: email.into(),
                source_revision: "1".into(),
                segment_key: "roster".into(),
                thread_key: None,
                occurred_at: NOW - DAY,
                trust: arca_brain::EventTrust::Direct,
                source_ref: json!({}),
                content_hash: hash(email),
            },
        )
        .unwrap()
        .value;
    store
        .add_alias(
            &brain::commit("participant-email", email),
            id,
            arca_brain::NewAlias {
                kind: arca_brain::AliasKind::Email,
                namespace: "meeting".into(),
                lookup_key: email.into(),
                verified: false,
                valid_from: NOW - DAY,
                valid_to: None,
            },
            &source.id,
        )
        .unwrap();
}

fn owed(
    f: &Fixture,
    who: &str,
    to: &str,
    what: &str,
    at: i64,
    due: Option<i64>,
    source: Value,
) -> arca_brain::Promise {
    use arca_brain::{EventChannel, EventTrust, NewEvent, NewPromise, SourceSpan};
    let store = &f.s.memory.store;
    let event = store
        .record_event(
            &brain::commit("source", what),
            NewEvent {
                channel: if source["meetingId"].is_string() {
                    EventChannel::Recording
                } else {
                    EventChannel::T3
                },
                source_account: "local".into(),
                source_object: what.into(),
                source_revision: "1".into(),
                segment_key: "body".into(),
                thread_key: None,
                occurred_at: at,
                trust: EventTrust::Direct,
                source_ref: source,
                content_hash: hash(what),
            },
        )
        .unwrap()
        .value;
    let p = store
        .add_promise(
            &brain::commit("owed", what),
            NewPromise {
                commitment_key: hash(what),
                promisor_id: who.into(),
                beneficiary_id: to.into(),
                action: what.into(),
                source_event_id: event.id,
                source_span: SourceSpan::Record,
                due: due.map(DueSpec::At),
            },
            None,
        )
        .unwrap()
        .value;
    changed_at(f, &p, at);
    p
}

async fn evidence(f: &Fixture, events: &[Event], at: i64) -> News {
    f.at(at);
    let settings = f.s.briefing.settings().unwrap().1;
    gather(&f.s, &settings, events, f.s.briefing.clock().now_ms())
        .await
        .unwrap()
}

async fn morning_at(f: &Fixture, at: i64) -> News {
    let event = super::super::ask_morning(&f.s.briefing, "sample").unwrap();
    evidence(f, &[event], at).await
}

fn note_told(f: &Fixture, news: &News, by: &str, at: i64) {
    let mut store = f.s.briefing.store.lock().unwrap();
    store.note_told(&news.told, by, at).unwrap();
}

fn actions<'a>(data: &'a Value, key: &str) -> Vec<&'a str> {
    data[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["what"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn only_people_present_bring_earlier_promises_in_both_directions() {
    let f = Fixture::new(json!([codex()]));
    let me = &f.s.memory.owner;
    let dana = person(&f, "Dana Lee");
    let alex = person(&f, "Alex");
    let other = person(&f, "Alex");
    let lee = person(&f, "Lee");
    let pat = person(&f, "Pat");
    bind_email(&f, &dana, "dana@example.test");
    bind_email(&f, &alex, "alex@example.test");
    let id = f.recording("Pat",json!({"participants":[{"name":"  DANA   lee ","email":"DANA@example.test"},{"name":"Alex"}],
        "segments":[{"text":"Pat and Lee will send this"}],"notes":{"title":"Pat","tldr":"Pat sent the quote."}}));
    let old = f.recording("Kickoff", json!({"createdAt":NOW-20*DAY}));
    let from = json!({"meetingId":old});
    owed(&f, me, &dana, "send", NOW - 5 * DAY, None, from.clone());
    owed(
        &f,
        &dana,
        me,
        "receive",
        NOW - 9 * DAY,
        Some(NOW + HOUR),
        from.clone(),
    );
    for (id, what) in [
        (&alex, "ambiguous"),
        (&other, "other"),
        (&lee, "partial"),
        (&pat, "mentioned"),
    ] {
        owed(&f, me, id, what, NOW - DAY, None, from.clone());
    }
    owed(
        &f,
        me,
        &dana,
        "same",
        NOW - HOUR,
        None,
        json!({"meetingId":id}),
    );
    let p = owed(&f, me, &dana, "unclear", NOW - 21 * DAY, None, from.clone());
    f.s.memory
        .store
        .open_review(
            &brain::commit("review", &p.id),
            "promise_owner",
            &p.id,
            "ask",
        )
        .unwrap();
    let event = |id: &str| {
        super::super::recording_finished(&f.s, id.parse().unwrap(), "notes");
        f.event(&format!("recording:{id}:notes"))
    };
    let news = evidence(&f, &[event(&id)], NOW).await;
    let key = "stillOpenWithThem";
    assert_eq!(actions(&news.data[0], key), ["receive", "send"]);
    let list = &news.data[0][key];
    assert_eq!(list[0]["who"], "Dana Lee");
    assert_eq!(list[0]["to"], "the owner");
    assert_eq!(list[1]["who"], "the owner");
    assert_eq!(list[1]["with"], "Dana Lee");
    assert_eq!(list[1]["source"], "Kickoff");
    assert!(list[0]["due"].is_string());
    let next = f.recording(
        "Next",
        json!({"participants":[{"name":"Alex","email":"alex@example.test","personId":alex}]}),
    );
    for (n, days, due) in [
        ("first", 10, Some(NOW)),
        ("second", 8, Some(NOW + DAY)),
        ("third", 2, None),
        ("last", 20, None),
    ] {
        owed(&f, me, &alex, n, NOW - days * DAY, due, from.clone());
    }
    let news = evidence(&f, &[event(&next)], NOW).await;
    assert_eq!(
        actions(&news.data[0], key),
        ["first", "second", "ambiguous", "third"]
    );
    assert_eq!(f.s.memory.store.list_people().unwrap().len(), 6);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn speaker_edits_without_an_email_do_not_establish_identity() {
    let f = Fixture::new(json!([codex()]));
    let dana = person(&f, "Dana");
    owed(
        &f,
        &dana,
        &f.s.memory.owner,
        "quote",
        NOW - 10 * DAY,
        None,
        chat("Old"),
    );
    let id = f.recording(
        "Call",
        json!({"choice":{},"notes":null,"transcriptionMs":0,"notesMs":0,
        "segments":[{"text":"Dana","startMs":0,"endMs":1000,"channel":"system"}]}),
    );
    super::super::recording_finished(&f.s, id.parse().unwrap(), "transcript");
    let events = [f.event(&format!("recording:{id}:transcript"))];
    let key = "stillOpenWithThem";
    assert!(actions(&evidence(&f, &events, NOW).await.data[0], key).is_empty());
    let path = f.dir.path().join("meetings").join(id).join("speakers.json");
    std::fs::write(path,json!({"names":{"source:system":"Dana","source:mic":"Someone else"},"voices":{},"turns":{}}).to_string()).unwrap();
    assert!(actions(&evidence(&f, &events, NOW).await.data[0], key).is_empty());
}

#[tokio::test]
async fn morning_thresholds_include_the_boundary_and_reject_self_words_and_open_reviews() {
    let f = Fixture::new(json!([codex()]));
    f.settings(|s| s.display_name = "Dana Lee".into());
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    let named = person(&f, "Dana Lee");
    let src = || chat("Kickoff");
    owed(
        &f,
        &alex,
        &named,
        "overdue",
        NOW - 20 * DAY,
        Some(NOW - DAY),
        src(),
    );
    owed(&f, &alex, me, "quiet", NOW - 7 * DAY, None, src());
    owed(
        &f,
        &alex,
        me,
        "future",
        NOW - 20 * DAY,
        Some(NOW + HOUR),
        src(),
    );
    owed(&f, me, &alex, "old", NOW - 1 - 60 * DAY, None, src());
    owed(&f, me, &alex, "fade", NOW - 14 * DAY, None, src());
    for word in ["Me", "나", "I", "Other"] {
        owed(
            &f,
            &alex,
            &person(&f, word),
            word,
            NOW - 30 * DAY,
            None,
            src(),
        );
    }
    for (who, to, what) in [(me, &alex, "unsure mine"), (&alex, me, "unsure theirs")] {
        let p = owed(&f, who, to, what, NOW - 25 * DAY, None, src());
        f.s.memory
            .store
            .open_review(
                &brain::commit("review", &p.id),
                "promise_owner",
                &p.id,
                "ask",
            )
            .unwrap();
    }
    let before = morning_at(&f, NOW - 1).await;
    assert!(actions(&before.data[0], "waitingFor").is_empty());
    assert_eq!(actions(&before.data[0], "maybeDone"), ["old"]);
    let at = morning_at(&f, NOW).await;
    assert_eq!(actions(&at.data[0], "waitingFor"), ["overdue", "quiet"]);
    assert_eq!(actions(&at.data[0], "maybeDone"), ["fade"]);
    let after = morning_at(&f, NOW + 1).await;
    assert_eq!(actions(&after.data[0], "waitingFor"), ["overdue", "quiet"]);
    assert_eq!(actions(&after.data[0], "maybeDone"), ["fade"]);
    assert_eq!(after.data[0]["due"], json!([]));
}

#[tokio::test]
async fn a_morning_brings_no_more_than_it_can_say_and_the_rest_comes_later() {
    let f = Fixture::new(json!([codex()]));
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    for days in [20, 17, 40, 35, 28] {
        owed(
            &f,
            &alex,
            me,
            &format!("in {days}"),
            NOW - days * DAY,
            None,
            chat("A"),
        );
        owed(
            &f,
            me,
            &alex,
            &format!("out {days}"),
            NOW - days * DAY,
            None,
            chat("B"),
        );
    }
    let p = owed(
        &f,
        me,
        &alex,
        "due",
        NOW - 25 * DAY,
        Some(NOW + HOUR),
        chat("C"),
    );
    let a = super::super::ask_morning(&f.s.briefing, "a").unwrap();
    let b = super::super::ask_morning(&f.s.briefing, "b").unwrap();
    let news = evidence(&f, &[a, b], NOW).await;
    assert_eq!(news.data.len(), 1);
    assert_eq!(news.told.deadlines[0].0, p.id);
    assert_eq!(news.checked.len(), 3);
    let mut told = vec![];
    let mut news = news;
    for day in 0..4 {
        let said = |key| actions(&news.data[0], key).join(", ");
        told.push([said("waitingFor"), said("maybeDone")]);
        note_told(&f, &news, "message", NOW + day);
        news = morning_at(&f, NOW + day + 1).await;
    }
    assert_eq!(
        told,
        [
            ["in 40, in 35", ""],
            ["in 28, in 20, in 17", ""],
            ["", "out 40, out 35, out 28"],
            ["", "out 20, out 17"],
        ]
    );
    assert!(news.data.is_empty());
}

#[tokio::test]
async fn a_date_long_past_is_asked_about_once_and_ancient_promises_stay_quiet() {
    let f = Fixture::new(json!([codex()]));
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    let past = |days: i64| Some(NOW - days * DAY);
    owed(&f, me, &alex, "missed", NOW - 20 * DAY, past(7), chat("A"));
    owed(
        &f,
        me,
        &alex,
        "ancient",
        NOW - 90 * DAY,
        past(61),
        chat("B"),
    );
    owed(&f, &alex, me, "forgotten", NOW - 61 * DAY, None, chat("C"));
    owed(&f, &alex, me, "late", NOW - 90 * DAY, past(10), chat("D"));
    // A moment earlier the date is still news of its own.
    let before = morning_at(&f, NOW - 1).await;
    assert_eq!(before.data[0]["due"].as_array().unwrap().len(), 1);
    assert_eq!(actions(&before.data[0], "maybeDone"), Vec::<&str>::new());
    let news = morning_at(&f, NOW).await;
    assert_eq!(news.data[0]["due"], json!([]));
    assert_eq!(actions(&news.data[0], "maybeDone"), ["missed"]);
    assert_eq!(actions(&news.data[0], "waitingFor"), ["late"]);
    note_told(&f, &news, "message", NOW);
    assert!(morning_at(&f, NOW + 1).await.data.is_empty());
}

#[tokio::test]
async fn local_promises_return_with_cloud_memory_off_after_missed_deadlines() {
    let f = Fixture::new(json!([codex()]));
    let cloud = super::super::super::cloud_memory::router(&f.s).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, cloud).await.unwrap() });
    let status: Value = reqwest::get(format!("http://{address}/v3/memory/cloud"))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    server.abort();
    assert_eq!(status["on"], false);

    let me = &f.s.memory.owner;
    let ari = person(&f, "Ari Finch");
    let invited = person(&f, "Max Reed");
    bind_email(&f, &ari, "ari@example.test");
    bind_email(&f, &invited, "max@example.test");
    let old = NOW - 21 * DAY;
    owed(
        &f,
        me,
        &ari,
        "send diagrams",
        old,
        Some(NOW - 8 * DAY),
        chat("Planning"),
    );
    owed(
        &f,
        &ari,
        me,
        "send figures",
        old,
        Some(NOW - 10 * DAY),
        chat("Planning"),
    );
    owed(
        &f,
        &ari,
        me,
        "send agenda",
        old + DAY,
        None,
        chat("Planning"),
    );

    let morning = morning_at(&f, NOW).await;
    assert_eq!(
        actions(&morning.data[0], "waitingFor"),
        ["send figures", "send agenda"]
    );
    assert_eq!(actions(&morning.data[0], "maybeDone"), ["send diagrams"]);
    note_told(&f, &morning, "morning message", NOW);
    assert!(morning_at(&f, NOW + 1).await.data.is_empty());

    owed(
        &f,
        me,
        &invited,
        "send invitee a draft",
        NOW - DAY,
        None,
        chat("Planning"),
    );
    let id = f.recording(
        "Next call",
        json!({
            "participants": [
                {"name":"Ari Finch","email":"ari@example.test","personId":ari},
                {"name":"Max Reed","email":"max@example.test","personId":invited,"source":"calendar","confirmed":false}
            ]
        }),
    );
    super::super::recording_finished(&f.s, id.parse().unwrap(), "notes");
    let news = evidence(&f, &[f.event(&format!("recording:{id}:notes"))], NOW).await;
    assert_eq!(
        actions(&news.data[0], "stillOpenWithThem"),
        ["send figures", "send diagrams", "send agenda"]
    );
}

#[tokio::test]
async fn a_new_history_commit_or_meeting_restarts_the_clock_and_deadlines_still_work() {
    let f = Fixture::new(json!([codex()]));
    f.main("codex").await;
    f.rules(json!([{"when":"colleague of","reply":"Still needed?"}]));
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    bind_email(&f, &alex, "alex@example.test");
    let mine = owed(&f, me, &alex, "outline", NOW - 21 * DAY, None, chat("A"));
    let theirs = owed(&f, &alex, me, "report", NOW - 17 * DAY, None, chat("B"));
    super::super::ask_morning(&f.s.briefing, "first").unwrap();
    f.pass().await;
    assert_eq!(f.prompts().len(), 1);
    let f = f.restart().await;
    {
        let store = f.s.briefing.store.lock().unwrap();
        assert!(
            store
                .dedup_seen(&mine.id, &format!("fade:{}", NOW - 21 * DAY))
                .unwrap()
        );
        assert!(
            store
                .dedup_seen(&theirs.id, &format!("silence:{}", NOW - 17 * DAY))
                .unwrap()
        );
    }
    f.at(NOW + DAY);
    f.pass().await;
    assert_eq!(f.prompts().len(), 1);
    assert_eq!(
        f.event("morning:2026-12-23").reason.as_deref(),
        Some("nothingNew")
    );
    let met = NOW + 2 * DAY;
    f.recording(
        "Met",
        json!({"createdAt":met,"participants":[{"name":"Alex","email":"alex@example.test"}]}),
    );
    f.recording(
        "Mention",
        json!({"createdAt":met+1,"segments":[{"text":"Alex"}]}),
    );
    let edit =
        f.s.memory
            .store
            .set_promise_due(
                &brain::commit("move", &theirs.id),
                &theirs.id,
                theirs.seq,
                Some(DueSpec::At(met + DAY)),
            )
            .unwrap()
            .value;
    let edit =
        f.s.memory
            .store
            .set_promise_due(&brain::commit("clear", &edit.id), &edit.id, edit.seq, None)
            .unwrap()
            .value;
    changed_at(&f, &edit, met + HOUR);
    let after = met + HOUR + 7 * DAY;
    assert!(morning_at(&f, after - 1).await.data.is_empty());
    let again = morning_at(&f, after).await;
    assert_eq!(
        again.told.signals,
        [(theirs.id, format!("silence:{}", met + HOUR))]
    );
    f.s.briefing
        .store
        .lock()
        .unwrap()
        .note_told(&again.told, "sent", after)
        .unwrap();
    assert!(morning_at(&f, met + 14 * DAY - 1).await.data.is_empty());
    let again = morning_at(&f, met + 14 * DAY).await;
    assert_eq!(
        again.told.signals,
        [(mine.id.clone(), format!("fade:{met}"))]
    );
    let now = met + 14 * DAY;
    f.s.memory
        .store
        .set_promise_due(
            &brain::commit("deadline", &mine.id),
            &mine.id,
            mine.seq,
            Some(DueSpec::At(now + HOUR)),
        )
        .unwrap();
    let open = records::commitments(&f.s.memory, &[], now).unwrap();
    let store = f.s.briefing.store.lock().unwrap();
    assert_eq!(due_soon(&open, &store, now, &TimeZone::UTC)[0].id, mine.id);
}

#[tokio::test]
async fn a_fade_question_folds_only_after_a_week_and_new_contact_unfolds_it() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    bind_email(&f, &alex, "alex@example.test");
    let other = person(&f, "Other");
    let p = owed(&f, me, &alex, "first", NOW - 20 * DAY, None, chat("A"));
    changed_at(&f, &p, NOW - 21 * DAY);
    owed(&f, me, &other, "second", NOW - DAY, None, chat("B"));
    owed(
        &f,
        me,
        &other,
        "overdue",
        NOW - 25 * DAY,
        Some(NOW - 10 * DAY),
        chat("C"),
    );
    let news = morning_at(&f, NOW).await;
    assert_eq!(
        news.told.signals[1],
        (p.id.clone(), format!("fade:{}", NOW - 20 * DAY))
    );
    assert_eq!(actions(&news.data[0], "maybeDone"), ["overdue", "first"]);
    note_told(&f, &news, "quiet", NOW);
    // The same signal is not repeated on the next morning.
    assert!(morning_at(&f, NOW + DAY).await.data.is_empty());
    let thread = f.s.detail(&main).await.unwrap();
    let order = async |at| {
        f.at(at);
        let lines = super::super::context::context(&f.s, &main, "hello", &thread)
            .await
            .lines;
        let start = lines
            .iter()
            .position(|l| l.starts_with("Open to-dos"))
            .unwrap();
        lines[start + 1..start + 4]
            .iter()
            .map(|s| s.split_whitespace().nth(1).unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let normal = ["first", "second", "overdue"];
    assert_eq!(order(NOW + 7 * DAY - 1).await, normal);
    assert_eq!(order(NOW + 7 * DAY).await, ["second", "overdue", "first"]);
    assert_eq!(
        order(NOW + 7 * DAY + 1).await,
        ["second", "overdue", "first"]
    );
    f.recording(
        "Call",
        json!({"participants":[{"name":"Alex","email":"alex@example.test"}]}),
    );
    assert_eq!(order(NOW + 8 * DAY).await, normal);
    assert_eq!(
        records::commitments(&f.s.memory, &[], NOW + 8 * DAY)
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn finished_or_rescheduled_while_writing_cancels_the_morning_without_spending_a_signal() {
    use super::super::fixture::until;
    for finish in [true, false] {
        let f = Fixture::new(json!([codex()]));
        f.main("codex").await;
        f.rules(json!([{"when":"colleague of","reply":"Check the draft?","hold":"go"}]));
        let me = &f.s.memory.owner;
        let alex = person(&f, "Alex");
        let (who, to) = if finish { (&alex, me) } else { (me, &alex) };
        let p = owed(&f, who, to, "draft", NOW - 22 * DAY, None, chat("Kickoff"));
        let event = super::super::ask_morning(&f.s.briefing, "write").unwrap();
        let s = f.s.clone();
        let writing = tokio::spawn(async move { super::super::pass(&s).await });
        until("the model to start", || !f.prompts().is_empty()).await;
        let command = brain::commit("update", &p.id);
        if finish {
            let evidence = arca_brain::Citation {
                event_id: p.source_event_id,
                span: arca_brain::SourceSpan::Record,
            };
            f.s.memory
                .store
                .set_promise_state(
                    &command,
                    &p.id,
                    p.seq,
                    arca_brain::PromiseState::Done { evidence },
                )
                .unwrap();
        } else {
            f.s.memory
                .store
                .set_promise_due(&command, &p.id, p.seq, Some(DueSpec::At(NOW + 4 * DAY)))
                .unwrap();
        }
        f.touch("go");
        writing.await.unwrap().unwrap();
        assert_eq!(f.event(&event.id).status, "waiting");
        f.pass().await;
        assert!(f.messages().is_empty());
        assert_eq!(f.event(&event.id).reason.as_deref(), Some("nothingNew"));
        let key = if finish { "silence" } else { "fade" };
        assert!(
            !f.s.briefing
                .store
                .lock()
                .unwrap()
                .dedup_seen(&p.id, &format!("{key}:{}", NOW - 22 * DAY))
                .unwrap()
        );
    }
}

#[tokio::test]
async fn a_page_with_the_owners_name_is_the_owner_and_not_somebody_they_met() {
    let f = Fixture::new(json!([codex()]));
    f.settings(|s| s.display_name = "Dana Lee".into());
    let me = &f.s.memory.owner;
    let twin = person(&f, "Dana Lee");
    bind_email(&f, &twin, "dana@example.test");
    let alex = person(&f, "Alex");
    bind_email(&f, &alex, "alex@example.test");
    // Their own promise under the second page keeps its reminder and is nobody else's.
    let soon = Some(NOW + HOUR);
    owed(&f, &twin, me, "own", NOW - 20 * DAY, soon, chat("A"));
    let news = morning_at(&f, NOW).await;
    assert_eq!(news.data[0]["due"].as_array().unwrap().len(), 1);
    assert_eq!(actions(&news.data[0], "waitingFor"), Vec::<&str>::new());
    let names = ["Dana Lee".to_owned()];
    let open = records::commitments(&f.s.memory, &names, NOW).unwrap();
    assert_eq!(open[0].mine, Some(true));
    owed(&f, me, &twin, "to the twin", NOW - 5 * DAY, None, chat("A"));
    let first = f.recording(
        "One",
        json!({"participants":[{"name":"Dana Lee","email":"dana@example.test"},{"name":"Alex","email":"alex@example.test"}]}),
    );
    let second = f.recording(
        "Two",
        json!({"participants":[{"name":"Alex","email":"alex@example.test"}]}),
    );
    // Said in the second one: it is that recording's own item, not an old promise in the first.
    let from = json!({"meetingId":second.to_uppercase()});
    owed(&f, me, &alex, "just said", NOW - HOUR, None, from);
    owed(&f, me, &alex, "earlier", NOW - 5 * DAY, None, chat("A"));
    let mut events = vec![];
    for id in [&first, &second] {
        super::super::recording_finished(&f.s, id.parse().unwrap(), "notes");
        events.push(f.event(&format!("recording:{id}:notes")));
    }
    let news = evidence(&f, &events, NOW).await;
    assert_eq!(actions(&news.data[0], "stillOpenWithThem"), ["earlier"]);
    assert_eq!(news.data[1]["stillOpenWithThem"], json!([]));
}

#[tokio::test]
async fn due_and_waiting_win_over_the_same_items_in_a_recording() {
    let f = Fixture::new(json!([codex()]));
    let me = &f.s.memory.owner;
    let alex = person(&f, "Alex");
    bind_email(&f, &alex, "alex@example.test");
    let due = owed(
        &f,
        me,
        &alex,
        "estimate",
        NOW - 10 * DAY,
        Some(NOW + HOUR),
        chat("First"),
    );
    owed(
        &f,
        &alex,
        me,
        "reply",
        NOW - 10 * DAY,
        Some(NOW - DAY),
        chat("First"),
    );
    // No room: a date, a reply and a recording fill the message. It is not counted as told.
    let pat = person(&f, "Pat");
    owed(&f, me, &pat, "slides", NOW - 20 * DAY, None, chat("First"));
    let id = f.recording(
        "Next",
        json!({"participants":[{"name":"Alex","email":"alex@example.test"}],
        "notes":{"title":"Next","promises":[{"what":"estimate","receipt":due.id}]}}),
    );
    super::super::recording_finished(&f.s, id.parse().unwrap(), "notes");
    let events = [
        f.event(&format!("recording:{id}:notes")),
        super::super::ask_morning(&f.s.briefing, "now").unwrap(),
    ];
    let news = evidence(&f, &events, NOW).await;
    assert_eq!(news.data.len(), 2);
    assert_eq!(news.data[0]["due"].as_array().unwrap().len(), 1);
    assert_eq!(actions(&news.data[0], "waitingFor"), ["reply"]);
    assert_eq!(actions(&news.data[0], "maybeDone"), Vec::<&str>::new());
    assert_eq!(news.data[1]["stillOpenWithThem"], json!([]));
    assert_eq!(news.data[1]["theirToDos"], json!([]));
    assert_eq!(news.checked.len(), 2);
}

#[tokio::test]
async fn cloud_wakes_match_the_actual_morning_for_each_signal_and_respect_quiet_hours() {
    use crate::desktop_chat::cloud_memory::project;
    for (what, mine, age, due, day, key) in [
        ("due soon", true, 1, Some(seoul(24, 8, 0)), 23, "due"),
        (
            "waiting on a date",
            false,
            3,
            Some(seoul(23, 9, 0)),
            24,
            "waitingFor",
        ),
        ("waiting in silence", false, 6, None, 24, "waitingFor"),
        (
            "old with date",
            true,
            20,
            Some(seoul(16, 9, 0)),
            23,
            "maybeDone",
        ),
        ("old without date", true, 17, None, 23, "maybeDone"),
    ] {
        let f = Fixture::new(json!([codex()]));
        f.rules(json!([{"when":"colleague of","reply":"Morning update"}]));
        let main = f.main("codex").await;
        let me = &f.s.memory.owner;
        let alex = person(&f, "Alex");
        let (who, to) = if mine { (me, &alex) } else { (&alex, me) };
        let p = owed(&f, who, to, what, NOW - age * DAY, due, chat("Project"));
        f.settings(|s| {
            s.enabled = false;
            s.morning_time = "06:00".into();
            s.quiet_end = "09:00".into();
            s.deadline_nudges = false;
        });
        let wake = || {
            project(f.dir.path(), &f.s.briefing).unwrap().0[&format!("promise:{}", p.id)]["wakeAt"]
                .as_i64()
        };
        assert_eq!(wake(), None);
        f.settings(|s| s.enabled = true);
        let at = seoul(day, 9, 0);
        assert_eq!(wake(), Some(at), "{what}");
        for d in 23..day {
            f.at(seoul(d, 9, 0));
            f.pass().await;
        }
        f.at(at - 1);
        f.pass().await;
        assert!(f.prompts().iter().all(|s| !s.contains(what)));
        f.at(at);
        f.pass().await;
        let prompts = f.prompts();
        let data: Value =
            serde_json::from_str(prompts.last().expect(what).split_once("DATA:\n").unwrap().1)
                .unwrap();
        let said = &data["news"][0][key];
        assert!(said.to_string().contains(what), "{what}: {said}");
        if key != "due" {
            assert_eq!(said[0]["id"], p.id);
            let context = super::super::context::context(&f.s, &main, "done", &json!({})).await;
            assert!(
                context
                    .lines
                    .iter()
                    .any(|line| line.contains("Promise references:") && line.contains(&p.id))
            );
            assert_eq!(wake(), None, "already told: {what}");
        } else {
            assert!(wake().is_none_or(|next| next > at + 7 * DAY));
        }
    }
}

#[tokio::test]
async fn a_recent_change_renews_the_reminder_for_an_old_promise() {
    let f = Fixture::new(json!([codex()]));
    let other = person(&f, "Robin");
    let p = owed(
        &f,
        &f.s.memory.owner,
        &other,
        "Old renewed promise",
        NOW - 90 * DAY,
        None,
        chat("Old"),
    );
    changed_at(&f, &p, NOW - 15 * DAY);
    f.settings(|s| {
        s.enabled = true;
        s.morning_time = "09:00".into();
        s.quiet_end = "09:00".into();
    });
    let wake = crate::desktop_chat::cloud_memory::project(f.dir.path(), &f.s.briefing)
        .unwrap()
        .0[&format!("promise:{}", p.id)]["wakeAt"]
        .as_i64();
    assert!(
        wake.is_some_and(|at| at > NOW && at <= NOW + DAY),
        "{wake:?}"
    );
    assert_eq!(
        actions(&morning_at(&f, NOW).await.data[0], "maybeDone"),
        ["Old renewed promise"]
    );
}

#[tokio::test]
async fn unidentified_legacy_promise_does_not_generate_a_deadline() {
    let f = Fixture::new(json!([codex()]));
    let other = person(&f, "Robin");
    let p = owed(
        &f,
        &other,
        &f.s.memory.arca,
        "Unconfirmed legacy task",
        NOW - DAY,
        Some(NOW + HOUR),
        chat("Old"),
    );
    let rows = records::commitments(&f.s.memory, &[], NOW).unwrap();
    let row = rows.iter().find(|row| row.id == p.id).unwrap();
    assert_eq!(row.mine, None);
    assert!(due_window(row).is_none());
}

#[tokio::test]
async fn the_transcript_and_notes_for_one_recording_reserve_one_morning_slot() {
    let f = Fixture::new(json!([codex()]));
    let other = person(&f, "Robin");
    for what in ["Waiting for a draft", "Waiting for an estimate"] {
        owed(
            &f,
            &other,
            &f.s.memory.owner,
            what,
            NOW - 10 * DAY,
            None,
            chat("Planning"),
        );
    }
    let id = f.recording("Planning", json!({}));
    let mut events = vec![super::super::ask_morning(&f.s.briefing, "a").unwrap()];
    for stage in ["notes", "transcript"] {
        super::super::recording_finished(&f.s, id.parse().unwrap(), stage);
        events.push(f.event(&format!("recording:{id}:{stage}")));
    }
    let news = evidence(&f, &events, NOW).await;
    assert_eq!(news.told.signals.len(), 2);
}
