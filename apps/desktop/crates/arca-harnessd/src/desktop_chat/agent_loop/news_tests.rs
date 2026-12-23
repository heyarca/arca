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
    let of = |names: &[String]| recording(&saved(&m), names, &ledger, &tz);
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
    let filed = recording(&saved(&m), &[], &ledger, &tz);
    assert_eq!(filed["theirToDos"][0]["what"], "초안");
}

#[test]
fn a_transcript_without_notes_brings_what_was_said() {
    let m = json!({"createdAt":NOW,"phase":"transcriptReady","segments":[
        {"startMs":0,"text":"시작할게요"},{"startMs":60_000,"text":"끝낼게요"}]});
    let data = recording(&saved(&m), &[], &Ledger(HashMap::new()), &TimeZone::UTC);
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
        let (open, ledger) = Ledger::read(&f.s.memory, &[], NOW, &TimeZone::UTC).unwrap();
        assert!(open.is_empty());
        {
            let store = f.s.briefing.store.lock().unwrap();
            assert!(due_today(&open, &store, NOW).is_empty());
            assert!(due_soon(&open, &store, NOW, &TimeZone::UTC).is_empty());
        }
        let evidence = recording(&saved(&m), &[], &ledger, &TimeZone::UTC);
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
