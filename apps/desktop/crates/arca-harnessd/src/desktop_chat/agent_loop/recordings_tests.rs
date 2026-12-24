//! Finding the recording a message is about, and the words that were said in it.
use super::super::fixture::seoul;
use super::*;
use serde_json::json;

fn rec(id: &str, at: i64, title: Option<&str>, said: &[&str]) -> Arc<Recording> {
    Arc::new(Recording {
        id: id.into(),
        created_at: at,
        title: title.map(str::to_owned),
        has_notes: title.is_some(),
        said: said
            .iter()
            .enumerate()
            .map(|(i, t)| (i as i64 * 60_000, (*t).to_owned()))
            .collect(),
        ..Default::default()
    })
}

#[test]
fn a_message_points_at_a_recording_by_time_or_by_a_word_of_its_title() {
    let rows = [
        rec("now", seoul(22, 14, 0), None, &[]),
        rec("morning", seoul(22, 9, 5), Some("파일럿 킥오프"), &[]),
        rec("yesterday", seoul(21, 15, 0), Some("Budget review"), &[]),
        rec("friday", seoul(18, 10, 0), Some("디자인 회의"), &[]),
    ];
    let tz = schedule::zone("Asia/Seoul").unwrap();
    let of = |message: &str| focus(&rows, message, seoul(22, 16, 0), &tz).map(|r| r.id.clone());
    let is = |id: &str| Some(id.to_owned());
    assert_eq!(of("오늘 아침 회의 정리해 줘"), is("morning"));
    assert_eq!(
        of("what did we decide in the meeting this morning?"),
        is("morning")
    );
    assert_eq!(of("어제 회의에서 뭐라고 했지"), is("yesterday"));
    assert_eq!(of("방금 녹음한 거 요약"), is("now"));
    assert_eq!(
        of("그 회의 내용 알려줘"),
        is("now"),
        "the newest one when it says no more"
    );
    assert_eq!(of("파일럿 얘기 다시"), is("morning"));
    assert_eq!(of("the budget numbers"), is("yesterday"));
    assert_eq!(of("그제 미팅"), None, "there was none that day");
    assert_eq!(of("파이썬 리스트 뒤집기"), None);
}

#[test]
fn passages_are_the_places_with_most_of_the_words() {
    let rows = [
        rec(
            "a",
            2,
            Some("A"),
            &[
                "납품은 미뤄요",
                "네",
                "그 납품 일정은 삼월로 해요",
                "좋아요",
            ],
        ),
        rec("b", 1, Some("B"), &["점심은 국밥", "납품 일정 확인"]),
    ];
    let found = passages(&rows, "납품 일정이 언제지?", 5);
    let places: Vec<(&str, &str)> = found
        .iter()
        .map(|p| (p.recording.id.as_str(), p.text.as_str()))
        .collect();
    assert_eq!(
        places,
        [
            ("a", "[2:00] 그 납품 일정은 삼월로 해요 좋아요"),
            ("b", "[1:00] 납품 일정 확인")
        ],
        "the line before is part of what is next to it"
    );
    assert!(passages(&rows, "그거 뭐였지", 5).is_empty());
    assert_eq!(passages(&rows, "납품", 1).len(), 1);
}

#[test]
fn words_are_compared_without_particles_and_small_talk() {
    let of = |text: &str| terms(text).into_iter().collect::<Vec<_>>();
    assert_eq!(
        of("오늘 회의에서 민수가 계약서를 말했지"),
        ["계약서", "말했지", "민수"]
    );
    assert_eq!(
        of("What did Hana say about the Pilot launch?"),
        ["hana", "launch", "pilot"]
    );
    assert!(of("이거 다시 알려줘").is_empty());
}

#[test]
fn a_changed_file_is_read_again_and_a_broken_or_foreign_one_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let write = |id: &str, text: &str| {
        let folder = dir.path().join("meetings").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("meeting.json"), text).unwrap();
    };
    let id = uuid::Uuid::new_v4().to_string();
    write(
        &id,
        r#"{"createdAt":5,"phase":"transcriptReady","notes":null,"segments":[]}"#,
    );
    write(&uuid::Uuid::new_v4().to_string(), "{");
    write("not-a-recording", r#"{"createdAt":9}"#);
    let rows = all(dir.path());
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].has_notes && !rows[0].from_phone);
    assert_eq!(rows[0].outcome(), Some("transcript"));
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(
        &id,
        r#"{"createdAt":5,"phase":"complete","origin":{"kind":"swiftArchive"},"notes":{"title":"견적"},"segments":[]}"#,
    );
    let now = one(dir.path(), &id).unwrap();
    assert_eq!(now.title.as_deref(), Some("견적"));
    assert!(now.imported);
    assert_eq!(now.outcome(), Some("notes"));
    assert!(one(dir.path(), "../../etc/passwd").is_none());
}

#[test]
fn a_recording_of_the_iphone_has_its_to_dos_and_its_title_in_the_phones_own_record() {
    let items = json!([
        {"id":"AAAAAAAA-1111-4111-8111-111111111111","text":"견적서 보내기","assigneeName":"민성","dueDay":"2026-12-28","dueText":"월요일"},
        {"id":"bbbbbbbb-1111-4111-8111-111111111111","text":"도면 확인","assigneeName":"지현","dueText":"다음 주"},
        {"id":"cccccccc-1111-4111-8111-111111111111","text":"회의실 예약","dueText":"금요일","dueCleared":true},
        {"id":"dddddddd-1111-4111-8111-111111111111","text":"  "}
    ]);
    let read = |notes: Value, relay: Value| {
        let mut relay = relay;
        relay["wire"]["actionItemsJSON"] = json!(STANDARD.encode(items.to_string()));
        let v = json!({"createdAt":5,"phase":"complete","notes":notes,"relay":relay,"segments":[]});
        Recording::parse("id", &v).unwrap()
    };
    let relay = json!({"local_author":false,"wire":{"title":"주간 회의"},
        "filed":{"aaaaaaaa-1111-4111-8111-111111111111":{"receipt":"promise-1","assignee":"민성"}}});
    let notes = json!({"title":"주간 회의","tldr":"- 견적을 보내기로 했다","topics":[],"decisions":[],"promises":[]});
    let r = read(notes.clone(), relay.clone());
    assert!(r.from_phone && r.has_notes);
    let seen: Vec<_> = r
        .actions
        .iter()
        .map(|a| {
            (
                a.who.as_str(),
                a.what.as_str(),
                a.due.as_deref(),
                a.receipt.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "민성",
                "견적서 보내기",
                Some("2026-12-28"),
                Some("promise-1")
            ),
            ("지현", "도면 확인", Some("다음 주"), None),
            ("", "회의실 예약", None, None),
        ]
    );

    // The phone names every recording, also one it has no notes for yet.
    let mut early = notes.clone();
    (early["title"], early["tldr"]) = (json!("Meeting"), json!(""));
    let mut waits = relay.clone();
    waits["announce_by"] = json!(9);
    waits["wire"]["title"] = json!("Meeting");
    let r = read(early.clone(), waits.clone());
    assert_eq!(
        (r.title.as_deref(), r.has_notes, r.outcome()),
        (None, false, None)
    );
    waits["announce_by"] = Value::Null;
    waits["wire"]["title"] = json!("주간 회의");
    let r = read(early, waits);
    assert_eq!(r.title.as_deref(), Some("주간 회의"));
    assert_eq!(r.outcome(), Some("transcript"));

    // One of this Mac's own that the phone has edited keeps the to-dos this Mac wrote.
    let mut own = notes;
    own["promises"] = json!([{"who":"나","what":"초안","due":null,"receipt":"promise-2"}]);
    let mut edited = relay;
    edited["local_author"] = json!(true);
    let r = read(own, edited);
    assert!(!r.from_phone);
    assert_eq!(r.actions.len(), 1);
    assert_eq!(r.actions[0].receipt.as_deref(), Some("promise-2"));
}

#[test]
fn a_long_transcript_is_sampled_over_its_whole_length() {
    let lines: Vec<String> = (0..1_000).map(|i| format!("line {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let r = rec("long", 0, None, &lines);
    let out = sample(&r, 1_600);
    assert_eq!(out[0], "[0:00] line 0");
    assert!(out.last().unwrap().contains("line 9"), "{:?}", out.last());
    assert!(out.join("").chars().count() <= 1_600);
    assert!(sample(&rec("empty", 0, None, &[]), 1_600).is_empty());
}
