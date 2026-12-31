use super::*;
use crate::desktop_chat::meetings::tests::{fixture, service_with};
use tempfile::tempdir;

#[tokio::test]
async fn summary_length_is_local_and_applies_only_to_the_next_note() {
    use crate::desktop_chat::idle::FromPhone;
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    s.save(&m).unwrap();
    let bytes = fs::read(s.folder(m.id).join("meeting.json")).unwrap();
    let normal = chunk(&m, 0, "", "", 96 * 1024, "").unwrap().1;
    assert!(serde_json::from_value::<SummaryLength>(json!("instructions")).is_err());
    assert!(
        set_length(
            State(s.clone()),
            Some(Extension(FromPhone)),
            Json(SummaryLength::Brief)
        )
        .await
        .is_err()
    );
    assert_eq!(json!(length(&s)), "standard");
    for (choice, phrase) in [
        (SummaryLength::Brief, "one line per topic"),
        (SummaryLength::Detailed, "supporting details"),
        (SummaryLength::Standard, ""),
    ] {
        let Json(saved) = set_length(State(s.clone()), None, Json(choice))
            .await
            .unwrap();
        assert_eq!(json!(saved), json!(choice));
        let Json(view) = detail(State(s.clone()), Path(m.id), None).await.unwrap();
        assert_eq!(view["summaryLength"], json!(choice));
        let Json(phone) = detail(State(s.clone()), Path(m.id), Some(Extension(FromPhone)))
            .await
            .unwrap();
        assert!(phone.get("summaryLength").is_none());
        for limit in [normal.len(), 96 * 1024] {
            let mut calls = 0;
            let _ = collect(&s,&m,("",""),"",limit,|text,indices| {
                calls+=1;
                assert!(text.len()<=limit);
                if limit==normal.len() || phrase.is_empty() { assert_eq!(text,normal); }
                else { assert!(text.contains(phrase)); }
                async move {
                    parse_note_text(r#"{"title":"Plan","tldr":"Summary","decisions":[],"topics":[],"promises":[]}"#,indices)
                }
            }).await.unwrap();
            assert_eq!(calls, 1);
        }
    }
    assert!(s.chat.engine.lock().await.is_none());
    assert_eq!(
        bytes,
        fs::read(s.folder(m.id).join("meeting.json")).unwrap()
    );
}

const WISH: &str = "decisions first, short lines";
const NOTE: &str = r#"{"title":"Plan","tldr":"Summary","decisions":[],"topics":[],"promises":[]}"#;

async fn style(s: &MeetingsApp, value: Value, phone: bool) -> Result<Value> {
    let phone = phone.then_some(Extension(crate::desktop_chat::idle::FromPhone));
    Ok(
        set_settings_route(State(s.clone()), phone, Json(json!({ "noteStyle": value })))
            .await?
            .0,
    )
}

#[tokio::test]
async fn note_style_is_saved_trimmed_cleared_limited_and_kept_on_this_mac() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let _ = set_settings(State(s.clone()), Json(json!({"ownerName":"Jordan Lee"})))
        .await
        .unwrap();
    let saved = style(&s, json!(format!("  {WISH}\n")), false)
        .await
        .unwrap();
    assert_eq!(saved["noteStyle"], WISH);
    assert_eq!(saved["ownerName"], "Jordan Lee");
    let on_disk: Value = read(&s.dir.join("preferences.json")).unwrap();
    assert_eq!(on_disk["noteStyle"], WISH);
    let Json(mine) = settings_route(State(s.clone()), None).await.unwrap();
    assert_eq!(mine["noteStyle"], WISH);
    assert_eq!(mine["summaryLength"], "standard");
    let Json(phone) = settings_route(
        State(s.clone()),
        Some(Extension(crate::desktop_chat::idle::FromPhone)),
    )
    .await
    .unwrap();
    assert!(phone.get("noteStyle").is_none() && phone.get("summaryLength").is_none());
    assert!(style(&s, json!("other"), true).await.is_err());
    assert_eq!(s.prefs().unwrap().note_style.as_deref(), Some(WISH));
    let other = set_settings_route(
        State(s.clone()),
        Some(Extension(crate::desktop_chat::idle::FromPhone)),
        Json(json!({"appLanguage":"en"})),
    )
    .await
    .unwrap();
    assert!(other.0.get("noteStyle").is_none());
    assert!(style(&s, json!("가".repeat(501)), false).await.is_err());
    assert!(style(&s, json!(7), false).await.is_err());
    assert_eq!(s.prefs().unwrap().note_style.as_deref(), Some(WISH));
    assert!(style(&s, json!("가".repeat(500)), false).await.is_ok());
    for empty in [json!(""), json!("  \n"), Value::Null] {
        let _ = style(&s, json!(WISH), false).await.unwrap();
        let cleared = style(&s, empty, false).await.unwrap();
        assert!(cleared.get("noteStyle").is_none());
        assert!(s.prefs().unwrap().note_style.is_none());
    }
    assert_eq!(s.prefs().unwrap().owner_name.as_deref(), Some("Jordan Lee"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_saved_at_the_same_time_keep_each_other() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    for round in 0..40 {
        let code = ["en", "ko"][round % 2];
        let one = |body: Value| {
            let s = s.clone();
            tokio::spawn(async move { set_settings(State(s), Json(body)).await.is_ok() })
        };
        let wish = one(json!({"noteStyle":format!("wish {round}")}));
        let language = one(json!({ "appLanguage": code }));
        assert!(wish.await.unwrap() && language.await.unwrap());
        let saved = s.prefs().unwrap();
        assert_eq!(saved.note_style, Some(format!("wish {round}")));
        assert_eq!(saved.app_language.as_deref(), Some(code));
    }
}

#[tokio::test]
async fn note_style_reaches_both_calls_and_never_changes_a_prompt_without_it() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let m = fixture(&s);
    let plain = chunk(&m, 0, "", "", 128 * 1024, "").unwrap().1;
    for choice in [
        SummaryLength::Brief,
        SummaryLength::Standard,
        SummaryLength::Detailed,
    ] {
        let _ = set_length(State(s.clone()), None, Json(choice))
            .await
            .unwrap();
        let _ = style(&s, Value::Null, false).await.unwrap();
        let mut expected = plain.clone();
        choice.apply(&mut expected, 128 * 1024);
        let mut got = plain.clone();
        Shape::load(&s).apply(&mut got, 128 * 1024);
        assert_eq!(got, expected);
        let _ = style(&s, json!(WISH), false).await.unwrap();
        let mut with = plain.clone();
        Shape::load(&s).apply(&mut with, 128 * 1024);
        assert!(with.starts_with(&expected) && with.contains(WISH) && with.len() > expected.len());
        // No room left: the prompt stays as it was.
        let mut full = plain.clone();
        Shape::load(&s).apply(&mut full, expected.len());
        assert!(!full.contains(WISH));
        let _ = style(&s, Value::Null, false).await.unwrap();
        let expected_topics = usize::from(!matches!(choice, SummaryLength::Brief));
        assert_eq!(calls(&s, &m, false).await, (1, expected_topics));
        let _ = style(&s, json!(WISH), false).await.unwrap();
        assert_eq!(calls(&s, &m, true).await, (1, expected_topics));
    }
}

/// Runs the notes with the saved settings and counts the first and the topics calls, each of which
/// must carry the wish exactly when `wished`.
async fn calls(s: &MeetingsApp, m: &Meeting, wished: bool) -> (usize, usize) {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let (main, topics) = (AtomicUsize::new(0), AtomicUsize::new(0));
    collect(s, m, ("", ""), "", 128 * 1024, |text, indices| {
        let (main, topics) = (&main, &topics);
        parallel::write(
            text,
            indices,
            length(s),
            128 * 1024,
            move |text, indices| async move {
                main.fetch_add(1, SeqCst);
                assert_eq!(text.contains(WISH), wished);
                parse_note_text(NOTE, indices)
            },
            move |text| async move {
                topics.fetch_add(1, SeqCst);
                assert_eq!(text.contains(WISH), wished);
                Ok::<_, Failure>(r#"{"topics":[{"title":"A","body":"b"}]}"#.to_owned())
            },
        )
    })
    .await
    .unwrap();
    (main.load(SeqCst), topics.load(SeqCst))
}

#[test]
fn mixed_language_names_require_a_matching_intro_or_an_addressed_handoff() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let mut rows = vec!["Welcome."; 13];
    rows.extend([
        "백엔드 김도윤입니다.",
        "Hi, Daniel Choi here.",
        "I'll take that.",
        "도윤 씨에게 확인해 보세요.",
        "제가 확인할게요.",
        "숙소는 지현 씨가 알아보기로 했죠?",
        "네, 제가 맡을게요.",
        "김도윤 님과 오늘 통화했어요.",
        "제가 자료 보낼게요.",
    ]);
    let mut voices = vec![Some(1); 13];
    voices.extend([
        Some(2),
        Some(3),
        Some(3),
        Some(2),
        Some(1),
        Some(1),
        Some(4),
        Some(1),
        Some(1),
    ]);
    m.segments = rows
        .iter()
        .map(|text| Segment {
            text: text.to_string(),
            ..m.segments[0].clone()
        })
        .collect();
    let raw = json!({"title":"준비","tldr":"확인","topics":[],"decisions":[],
        "promises":[{"who":"김도윤","what":"다른 화자","segment":15},
            {"who":"Daniel Choi","what":"원인 조사","segment":15},
            {"who":"도윤","what":"수신자","segment":17},
            {"who":"지현","what":"숙소 검토","segment":19},
            {"who":"김도윤","what":"단순 언급","segment":21}]});
    let mut draft = parse_note_text(&raw.to_string(), 0..rows.len()).unwrap();
    attribution(&mut draft, &m, &voices);
    assert_eq!(
        draft
            .notes
            .promises
            .iter()
            .map(|p| p.who.as_str())
            .collect::<Vec<_>>(),
        ["화자 3", "Daniel Choi", "화자 1", "지현", "화자 1"]
    );
}

#[test]
fn conflicting_introductions_do_not_name_a_later_speaker() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.segments = [
        "저는 오지훈입니다.",
        "안녕하세요. 저는 김유리입니다.",
        "제가 할게요.",
    ]
    .iter()
    .map(|text| Segment {
        text: text.to_string(),
        channel: Some("mic".into()),
        ..m.segments[0].clone()
    })
    .collect();
    let raw = json!({"title":"준비","tldr":"확인","topics":[],"decisions":[],
        "participants":[{"name":"오지훈","segment":0},{"name":"김유리","segment":1}],
        "promises":[{"who":"오지훈","what":"예산 검토","segment":2}]});
    for (label, expected) in [(1, "화자 1"), (2, "오지훈")] {
        let mut draft = parse_note_text(&raw.to_string(), 0..3).unwrap();
        let voices = [Some(1), Some(label), Some(1)];
        attribution(&mut draft, &m, &voices);
        assert_eq!(draft.notes.promises[0].who, expected);
    }
}

#[test]
fn an_unassigned_promise_does_not_inherit_the_preceding_speakers_name() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.segments = [
        Segment {
            start_ms: 0,
            end_ms: 1000,
            text: "My name is Alex.".into(),
            ..m.segments[0].clone()
        },
        Segment {
            start_ms: 1000,
            end_ms: 2000,
            text: "I'll send the report.".into(),
            ..m.segments[0].clone()
        },
    ]
    .into();
    let raw = json!({"title":"Handoff","tldr":"Send report","topics":[],"decisions":[],
        "promises":[{"who":"Alex","what":"Send report","segment":1}]});
    for (second, expected) in [(None, "Unknown"), (Some(1), "Alex")] {
        let mut draft = parse_note_text(&raw.to_string(), 0..2).unwrap();
        attribution(&mut draft, &m, &[Some(1), second]);
        assert_eq!(draft.notes.promises[0].who, expected);
    }
}

#[test]
fn a_missing_diarizer_never_turns_invented_names_into_people() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let raw = json!({"title":"Handoff","tldr":"Send report","topics":[],"decisions":[],
        "promises":[{"who":"Ghost","what":"Send report","beneficiary":"Imaginary","segment":0}]});
    let mut draft = parse_note_text(&raw.to_string(), 0..1).unwrap();
    attribution(&mut draft, &m, &[]);
    let item = &draft.notes.promises[0];
    assert_eq!(item.who, "Unknown");
    assert_eq!(item.beneficiary, None);
    m.notes = Some(draft.notes);
    persist(&s, &mut m).unwrap();
    persist(&s, &mut m).unwrap();
    assert!(
        s.brain()
            .list_people()
            .unwrap()
            .iter()
            .all(|person| person.id == s.chat.memory.owner)
    );
    let saved = s.brain().list_promises(None).unwrap();
    assert_eq!(saved.len(), 1);
    assert_ne!(saved[0].promisor_id, s.chat.memory.owner);
}

#[test]
fn malformed_reconciliation_metadata_cannot_discard_a_valid_paid_note() {
    let mut raw = json!({"title":"Handoff","tldr":"Send report","topics":[],"decisions":[],
        "promises":[{"who":"Alex","what":"Send report","segment":0}]});
    for bad in [
        json!(null),
        json!("all"),
        json!({"promises":[0,"x",-2],"topics":4}),
    ] {
        raw["replaces"] = bad;
        let parsed = parse_note_text(&raw.to_string(), 0..1).unwrap();
        assert_eq!(parsed.notes.promises[0].what, "Send report");
        assert!(parsed.replaces.promises.is_empty());
    }
}

#[test]
fn a_retirement_needs_a_replacement_or_an_explicit_cancellation() {
    let first = json!({"title":"Plan","tldr":"Send price","topics":[],"decisions":[],
        "promises":[{"who":"Alex","what":"Send price","segment":0}]});
    let second = json!({"title":"Plan","tldr":"No other business","topics":[],"decisions":[],
        "promises":[],"replaces":{"promises":[0]}});
    let mut draft = Some(parse_note_text(&first.to_string(), 0..1).unwrap());
    append(
        &mut draft,
        parse_note_text(&second.to_string(), 1..2).unwrap(),
    );
    assert_eq!(draft.unwrap().notes.promises.len(), 1);
}

#[tokio::test]
async fn cancelling_a_different_topic_or_citing_an_old_chunk_cannot_drop_an_action() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    for (sentence, source, expected) in [
        ("We cancelled the venue reservation.", 1, 0),
        ("We cancelled the venue reservation.", 0, 1),
        ("We cancelled the newsletter.", 1, 1),
        ("Should we cancel the venue reservation?", 1, 1),
        ("We have not cancelled the venue reservation.", 1, 1),
        ("Not cancelled, the venue reservation is still on.", 1, 1),
        (
            "We cancelled the dinner. The venue reservation stands.",
            1,
            1,
        ),
        ("숙소 예약은 유지하고, 식사만 취소했습니다.", 1, 1),
        ("The reservation is confirmed.", 1, 1),
        ("숙소 예약을 취소했습니다.", 1, 0),
        ("숙소 예약은 취소하지 않습니다.", 1, 1),
    ] {
        let mut m = fixture(&s);
        m.segments[0].text = "I'll make the venue reservation. ".repeat(160);
        m.segments.push(Segment {
            text: sentence.to_owned(),
            ..m.segments[0].clone()
        });
        let limit = prompt(&m, 0..1, "", "", &[]).len() + 1;
        let task = if sentence.starts_with("숙소") {
            "숙소 예약"
        } else {
            "Make venue reservation"
        };
        let draft = collect(&s, &m, ("", ""), "", limit, |text, indices| async move {
            let mut meta =
                json!({"title":"Plan","tldr":"Status","topics":[], "decisions":[], "promises":[]});
            if indices.start == 0 {
                meta["promises"] = json!([{"who":"Unknown","what":task,"segment":0}]);
            } else {
                assert!(text.contains("Earlier draft JSON"));
                meta["replaces"] = json!({"cancelled":[{"promise":0,"segment":source}]});
            }
            parse_note_text(&meta.to_string(), indices)
        })
        .await
        .unwrap();
        assert_eq!(
            draft.notes.promises.len(),
            expected,
            "{sentence} [{source}]"
        );
    }
}

#[test]
fn an_unrelated_replacement_cannot_erase_a_prior_action() {
    let draft = |name: &str, step: &str, i| {
        parse_note_text(
            &json!({"title":"Plan","tldr":"Status","topics":[],
        "decisions":[], "promises":[{"who":name,"what":step,"segment":i}],
        "replaces":{"promises":[0]}})
            .to_string(),
            i..i + 1,
        )
        .unwrap()
    };
    let mut earlier = Some(draft("Lee", "Book venue", 0));
    append(&mut earlier, draft("Rae", "Share budget", 1));
    assert_eq!(earlier.unwrap().notes.promises.len(), 2);
}

#[test]
fn malformed_optional_people_do_not_lose_the_note_or_bypass_citation_checks() {
    let mut raw = json!({"title":"Handoff","tldr":"Check prices.","topics":[],"decisions":[],
        "participants":["Speaker 3",null,{"name":"Jin","segment":0},{"name":"Wrong","segment":12}],
        "promises":[{"who":"Speaker 1","what":"Check prices","beneficiary":"null","due":"null","segment":0}]});
    let draft = parse_note_text(&raw.to_string(), 0..2).unwrap();
    assert_eq!(draft.participants.len(), 1);
    assert_eq!(draft.participants[0].name, "Jin");
    assert_eq!(draft.notes.promises[0].beneficiary, None);
    assert_eq!(draft.notes.promises[0].due, None);
    raw["promises"][0]["segment"] = json!(2);
    assert!(parse_note_text(&raw.to_string(), 0..2).is_err());
    raw["promises"][0]["segment"] = json!(0);
    raw["promises"][0]["due"] = json!("2025-02-29");
    assert!(parse_note_text(&raw.to_string(), 0..2).is_err());
}

#[test]
fn an_accidental_suffix_is_not_a_self_introduction() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.segments[0].text = "지금은 세 시입니다. 시님 발표 후 제가 확인할게요.".into();
    let raw = json!({"title":"일정","tldr":"일정 확인","topics":[],"decisions":[],
        "participants":[{"name":"시","segment":0}],
        "promises":[{"who":"시","what":"확인","segment":0}]});
    let mut draft = parse_note_text(&raw.to_string(), 0..1).unwrap();
    attribution(&mut draft, &m, &[Some(2)]);
    assert!(draft.participants.is_empty());
    assert_eq!(draft.notes.promises[0].who, "화자 2");
    m.segments[0].text = "저는 시입니다. 제가 확인할게요.".into();
    let mut draft = parse_note_text(&raw.to_string(), 0..1).unwrap();
    attribution(&mut draft, &m, &[Some(2)]);
    assert_eq!(draft.notes.promises[0].who, "시");
}

#[test]
fn an_out_of_range_citation_cannot_bypass_the_date_format_check() {
    let raw = json!({"title":"Status","tldr":"Testing","topics":[],"decisions":[],
        "promises":[{"who":"Speaker 1","what":"Report","segment":0,"due":"2025-02-29","dueSegment":100}]});
    assert!(parse_note_text(&raw.to_string(), 0..1).is_err());
}

#[test]
fn a_repeated_weekday_can_use_the_immediately_requested_week_only() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let source = m.segments[0].clone();
    let ask = "태양쌤, 초안을 다음 주 월요일까지 공유해 주세요.";
    let yes = "네, 월요일까지 드릴게요.";
    for (request, reply, gap, expected) in [
        (ask, yes, 480, Some("2025-11-10")),
        (
            "Could you send the draft by next Monday?",
            "Yes, I'll send it by Monday.",
            0,
            Some("2025-11-10"),
        ),
        (ask, "월요일까지요? 확인해 볼게요.", 300, None),
        (ask, "월요일까지는 못 드려요.", 300, None),
        (ask, "화요일까지 드릴게요.", 300, None),
        (ask, "네, 드릴게요.", 300, None),
        ("다음 주 월요일까지는 취소죠.", yes, 300, None),
        (
            "다음 주 월요일까지 부탁해요. 아니, 취소할게요.",
            yes,
            300,
            None,
        ),
        ("다음 주 월요일은 출장입니다.", yes, 300, None),
        (
            "이번 주 금요일이나 다음 주 월요일까지 부탁해요.",
            yes,
            300,
            None,
        ),
        (ask, yes, 40_000, None),
    ] {
        m.segments = vec![
            Segment {
                start_ms: 0,
                end_ms: 3500,
                text: request.into(),
                ..source.clone()
            },
            Segment {
                start_ms: 3500 + gap,
                end_ms: 5800 + gap,
                text: reply.into(),
                ..source.clone()
            },
        ];
        let raw = json!({"title":"초안","tldr":"작성","topics":[],"decisions":[],
            "promises":[{"who":"화자 2","what":"초안 공유","due":"2025-11-10","segment":1,"dueSegment":1}]});
        let mut draft = parse_note_text(&raw.to_string(), 0..2).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(2)]);
        assert_eq!(
            draft.notes.promises[0].due.as_deref(),
            expected,
            "{request} {reply} {gap}"
        );
    }
}

#[test]
fn neither_unlisted_contradictory_intros_nor_two_merged_intros_identify_the_owner() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    for (intro, next) in [
        ("저는 오지훈입니다.", "저는 김유리입니다."),
        ("저는 오지훈입니다. 개발팀 김유리입니다.", "좋아요."),
    ] {
        m.segments = [intro, next, "제가 맡을게요."]
            .map(|line| Segment {
                text: line.into(),
                ..template.clone()
            })
            .into();
        let raw = json!({"title":"제작","tldr":"제작","topics":[],"decisions":[],
            "participants":[{"name":"오지훈","segment":0}],
            "promises":[{"who":"오지훈","what":"제작","segment":2}]});
        let mut draft = parse_note_text(&raw.to_string(), 0..3).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(1), Some(1)]);
        assert_eq!(draft.notes.promises[0].who, "화자 1");
    }
}

#[test]
fn deadlines_and_speaker_names_need_separate_evidence() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let template = m.segments[0].clone();
    m.segments = [
        "비님은 다음 주 휴가시죠?",
        "그럼 제가 보고서를 15일까지 보낼게요.",
        "11일로 하죠.",
        "11일이요. 알겠습니다.",
        "검수는 제가 할게요.",
        "제가 내일까지 자료 넘길게요.",
        "일정은 지현 씨에게 물어볼게요.",
        "이번 주 금요일에 승인 올릴게요.",
    ]
    .map(|line| Segment {
        text: line.into(),
        ..template.clone()
    })
    .into();
    let raw = json!({"title":"일정","tldr":"일정 확정","topics":[],"decisions":[],
    "participants":[{"name":"비","segment":0},{"name":"지현","segment":6}],
    "promises":[
        {"who":"비","what":"보고서 전달","due":"2025-11-11","segment":1,"dueSegment":3},
        {"who":"화자 2","what":"검수","due":"2025-11-11","segment":4},
        {"who":"제가","what":"자료 공유","due":"2025-11-07","segment":5},
        {"who":"미확인","what":"일정 확인","due":"2025-11-05","segment":6,"dueSegment":99},
        {"who":"저","what":"승인 요청","due":"2025-11-07","segment":7}
    ]});
    let mut draft = parse_note_text(&raw.to_string(), 0..8).unwrap();
    attribution(
        &mut draft,
        &m,
        &[
            Some(2),
            Some(1),
            Some(2),
            Some(1),
            Some(3),
            Some(1),
            None,
            Some(2),
        ],
    );
    let p = &draft.notes.promises;
    assert_eq!(p[0].who, "화자 1");
    assert_eq!(p[0].due.as_deref(), Some("2025-11-11"));
    assert_eq!(p[1].due, None);
    assert_eq!(p[2].due.as_deref(), Some("2025-11-06"));
    assert_eq!(p[3].who, "미확인");
    assert_eq!(p[3].due, None);
    assert_eq!(p[4].due.as_deref(), Some("2025-11-07"));
    assert_eq!(draft.participants.len(), 1);
    assert_eq!(draft.participants[0].name, "지현");
}

#[tokio::test]
async fn a_chunk_without_prior_context_cannot_erase_existing_items() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.segments.push(m.segments[0].clone());
    let limit = prompt(&m, 0..1, "", "", &[]).len() + 1;
    let draft = collect(&s, &m, ("", ""), "", limit, |text, indices| async move {
        assert!(!text.contains("Earlier draft JSON"));
        let line = format!("Item {}", indices.start);
        parse_note_text(
            &json!({"title":"Agenda","tldr":line,"topics":[],"decisions":[line],
            "promises":[],"replaces":{"summary":[0],"decisions":[0]}})
            .to_string(),
            indices,
        )
    })
    .await
    .unwrap();
    assert_eq!(draft.notes.decisions, ["Item 0", "Item 1"]);
    assert_eq!(draft.notes.tldr, "Item 0\nItem 1");
}

#[test]
fn an_anonymous_promise_stays_in_the_note_without_creating_a_person() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let p = &mut m.notes.as_mut().unwrap().promises[0];
    p.who = "화자 2".into();
    p.beneficiary = None;
    persist(&s, &mut m).unwrap();
    persist(&s, &mut m).unwrap();
    assert!(
        s.brain()
            .list_people()
            .unwrap()
            .iter()
            .all(|person| person.id == s.chat.memory.owner)
    );
    assert!(s.brain().list_promises(None).unwrap().is_empty());
    let item = &m.notes.unwrap().promises[0];
    assert!(item.receipt.is_none());
    assert_eq!(item.segment, 0);
    assert_eq!(item.what, "Send report");
}

#[test]
fn an_explicit_correction_retires_only_cited_items_in_a_previous_chunk() {
    let make = |who: &str, what: &str, segment, replaces: Value| {
        parse_note_text(
            &json!({
                "title":"Project","tldr":what, "decisions":[what], "topics":[],
                "promises":[{"who":who,"what":what,"segment":segment}], "replaces":replaces
            })
            .to_string(),
            segment..segment + 1,
        )
        .unwrap()
    };
    let mut draft = Some(make("Rae", "Ship on the 15th", 0, json!({})));
    append(&mut draft, make("Mina", "Share test results", 1, json!({})));
    append(
        &mut draft,
        make(
            "Jun",
            "Ship on the 11th",
            2,
            json!({"summary":[0],"decisions":[0],"promises":[0]}),
        ),
    );
    let notes = draft.unwrap().notes;
    assert_eq!(notes.tldr, "Share test results\nShip on the 11th");
    assert_eq!(notes.decisions, ["Share test results", "Ship on the 11th"]);
    assert_eq!(
        notes.promises.iter().map(|p| &p.who).collect::<Vec<_>>(),
        ["Mina", "Jun"]
    );
}

#[test]
fn named_requests_can_resolve_one_spoken_given_name_but_never_guess_a_surname() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    let intro = "운영팀 이나영입니다. 개발팀 신아람입니다.";
    let request = "나영님이 대신 초안 잡아주실 수 있나요?";
    let yes = "네, 다음 주 수요일까지 드리겠습니다.";
    let cases = [
        (intro, request, yes, "이나영", true),
        (intro, request, yes, "김나영", false),
        (
            intro,
            "나영님, 언제 받을 수 있을까요?",
            "금요일까지 드릴게요.",
            "이나영",
            true,
        ),
        (
            "이나영입니다. 개발팀 김나영입니다.",
            request,
            yes,
            "이나영",
            false,
        ),
        ("이나영 씨가 출장 중입니다.", request, yes, "이나영", false),
        (
            intro,
            "나영님에게 보내주실 수 있나요?",
            yes,
            "이나영",
            false,
        ),
        (
            intro,
            "나영님이 말했어요. 아람님, 맡아 주세요.",
            yes,
            "이나영",
            false,
        ),
        (intro, request, "죄송한데 못 드리겠습니다.", "이나영", false),
        (intro, request, "아람님이 드리겠습니다.", "이나영", false),
        (
            "",
            "민주쌤, 자료 공유해 주세요.",
            "네, 월요일까지 드릴게요.",
            "민주",
            true,
        ),
        (
            "",
            "아람님이 좀 나눠주시면요.",
            "제가 절반 맡을게요.",
            "아람",
            true,
        ),
    ];
    for (intro, request, answer, owner, expected) in cases {
        m.segments = [intro, request, answer]
            .map(|line| Segment {
                text: line.into(),
                ..template.clone()
            })
            .into();
        assert_eq!(
            identity::supported(&m, &[Some(2), Some(1), Some(3)], 2, owner, &[]),
            expected,
            "{intro} / {request} / {answer} / {owner}"
        );
    }
}

#[test]
fn a_role_can_bind_a_unique_voice_but_not_a_shared_microphone() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    for intro in [
        "현장 소장 장현우입니다.",
        "설계 장현우입니다.",
        "자재 장현우입니다.",
    ] {
        m.segments = [intro, "설계 이나영입니다.", "제가 접수하겠습니다."]
            .map(|line| Segment {
                text: line.into(),
                ..template.clone()
            })
            .into();
        assert!(identity::supported(
            &m,
            &[Some(1), Some(2), Some(1)],
            2,
            "장현우",
            &[]
        ));
        assert!(!identity::supported(&m, &[Some(1); 3], 2, "장현우", &[]));
    }
}

#[test]
fn a_bare_friday_reply_does_not_change_next_friday_to_this_week() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let template = m.segments[0].clone();
    for (reply, proposed, expected) in [
        ("금요일까지 드릴게요.", "2025-11-07", None),
        ("금요일까지 드릴게요.", "2025-11-14", Some("2025-11-14")),
        ("금요일까지 못 드릴게요.", "2025-11-07", None),
        ("금요일까지 못 드릴게요.", "2025-11-14", None),
        (
            "이번 주 금요일까지 드릴게요.",
            "2025-11-07",
            Some("2025-11-07"),
        ),
    ] {
        m.segments = vec![
            Segment {
                start_ms: 0,
                end_ms: 1000,
                text: "다음 주 금요일까지 부탁해요.".into(),
                ..template.clone()
            },
            Segment {
                start_ms: 1200,
                end_ms: 3000,
                text: reply.into(),
                ..template.clone()
            },
        ];
        let raw = json!({"title":"초안","tldr":"작성","topics":[],"decisions":[],
            "promises":[{"who":"화자 2","what":"초안 공유","due":proposed,"segment":1}]});
        let mut draft = parse_note_text(&raw.to_string(), 0..2).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(2)]);
        assert_eq!(
            draft.notes.promises[0].due.as_deref(),
            expected,
            "{reply} {proposed}"
        );
    }
}

#[test]
fn a_revised_deadline_retains_both_sources_across_reopen() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let template = m.segments[0].clone();
    m.segments = [
        "15일까지 제가 초안을 보낼게요.",
        "11일로 하죠.",
        "네, 11일로 하겠습니다.",
        "다음 주 금요일까지 회신 부탁해요.",
        "네, 금요일까지 드릴게요.",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, line)| Segment {
        start_ms: i as i64 * 2000,
        end_ms: i as i64 * 2000 + 1800,
        text: line.into(),
        ..template.clone()
    })
    .collect();
    let data = json!({"title":"기한","tldr":"정정","topics":[],"decisions":[],"promises":[
        {"who":"미확인","what":"초안","segment":0,"due":"2025-11-11","dueSegment":2},
        {"who":"미확인","what":"회신","segment":4,"due":"2025-11-14","dueSegment":4},
        {"who":"미확인","what":"잘못된 기한","segment":0,"due":"2025-11-08","dueSegment":2},
        {"who":"미확인","what":"잘못된 출처","segment":0,"due":"2025-11-15","dueSegment":"x"},
        {"who":"미확인","what":"같은 발화","segment":0,"due":"2025-11-15"}
    ]});
    let mut draft = parse_note_text(&data.to_string(), 0..5).unwrap();
    attribution(&mut draft, &m, &[]);
    m.notes = Some(draft.notes);
    s.save(&m).unwrap();
    let saved = json!(s.get(m.id).unwrap().notes.unwrap());
    let items = saved["promises"].as_array().unwrap();
    assert_eq!(items[0]["segment"], 0);
    assert_eq!(items[0]["dueSegment"], 2);
    assert_eq!(items[1]["segment"], 4);
    assert_eq!(items[1]["dueSegment"], 3);
    for row in &items[2..4] {
        assert!(row["due"].is_null());
        assert!(row.get("dueSegment").is_none());
    }
    assert_eq!(items[4]["due"], "2025-11-15");
    assert!(items[4].get("dueSegment").is_none());
}

#[test]
fn a_delayed_reply_or_another_person_with_the_same_given_name_is_not_a_handoff() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    for (intro, at, expected) in [
        ("안녕하세요, 이나영입니다.", 6000, true),
        ("이나영입니다. 김나영입니다.", 6000, false),
        ("저는 이나영입니다.", 82_000, false),
        ("저는 이나영입니다.", 500, false),
    ] {
        m.segments = [intro, "나영님, 메모 공유 부탁해요.", "네, 제가 공유할게요."]
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let start_ms = [0, 3000, at][i];
                Segment {
                    start_ms,
                    end_ms: start_ms + 2000,
                    text: line.into(),
                    ..template.clone()
                }
            })
            .collect();
        assert_eq!(
            identity::supported(&m, &[Some(3), Some(1), Some(2)], 2, "이나영", &[]),
            expected,
            "{intro} {at}"
        );
    }
}

#[test]
fn only_a_corroborated_offer_can_confirm_a_second_explicit_assignment_to_the_same_voice() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    for (earlier, reply, later, voice, expected) in [
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "장비도 제가 확인할게요.",
            Some(2),
            "예준",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "제가 일정 잡을게요.",
            Some(2),
            "예준",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "장비는 민호님이 확인할게요.",
            Some(2),
            "화자 2",
        ),
        (
            "예준님에게 보내 주세요.",
            "제가 맡을게요.",
            "장비도 제가 확인할게요.",
            Some(2),
            "화자 2",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "저는 어렵습니다.",
            "장비도 제가 확인할게요.",
            Some(2),
            "화자 2",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "장비도 제가 확인할게요.",
            Some(3),
            "화자 3",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "장비도 제가 확인할게요.",
            None,
            "미확인",
        ),
        (
            "예준님, 공지 좀 맡아 주세요.",
            "제가 맡을게요.",
            "저는 김아람입니다. 장비도 제가 확인할게요.",
            Some(2),
            "화자 2",
        ),
    ] {
        m.segments = [earlier, reply, "다음으로 장비는요?", later]
            .into_iter()
            .enumerate()
            .map(|(i, line)| Segment {
                text: line.into(),
                start_ms: i as i64 * 3000,
                end_ms: i as i64 * 3000 + 2500,
                ..template.clone()
            })
            .collect();
        let raw = json!({"title":"회의","tldr":"내용","topics":[],"decisions":[],
            "participants":[{"name":"예준","segment":0}],
            "promises":[{"who":"예준","what":"공지","segment":1},{"who":"예준","what":"장비","segment":3}]});
        let mut draft = parse_note_text(&raw.to_string(), 0..4).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(2), Some(1), voice]);
        assert_eq!(
            draft.notes.promises[1].who, expected,
            "{earlier} {reply} {later} {voice:?}"
        );
    }
}

#[test]
fn two_directly_addressed_people_on_one_voice_do_not_lend_their_names_to_later_offers() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    m.segments = [
        "예준님, 공지 맡아 주세요.",
        "제가 맡을게요.",
        "소라님, 배송 부탁해요.",
        "제가 할게요.",
        "장비도 제가 확인할게요.",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, line)| Segment {
        text: line.into(),
        start_ms: i as i64 * 3000,
        end_ms: i as i64 * 3000 + 2500,
        ..template.clone()
    })
    .collect();
    let raw = json!({"title":"회의","tldr":"내용","topics":[],"decisions":[],
        "participants":[{"name":"예준","segment":0}],
        "promises":[{"who":"예준","what":"장비","segment":4},{"who":"예준","what":"공지","segment":1}]});
    let mut draft = parse_note_text(&raw.to_string(), 0..5).unwrap();
    attribution(
        &mut draft,
        &m,
        &[Some(1), Some(2), Some(1), Some(2), Some(2)],
    );
    assert_eq!(draft.notes.promises[0].who, "화자 2");
    assert_eq!(draft.notes.promises[1].who, "예준");
}

#[test]
fn never_fill_a_missing_weekday_immediately_followed_by_a_postponement() {
    let root = tempdir().unwrap();
    let s = service_with(root.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    m.segments[0].text = "영상은 제가 금요일까지 찍어둘게요.".into();
    m.segments[0].end_ms = 4000;
    let input = json!({"title":"촬영","tldr":"촬영 일정","topics":[],"decisions":[],
         "promises":[{"who":"화자 1","what":"영상 금요일까지 촬영하기","segment":0,"due":null}]});
    for (reply, expected) in [
        ("금요일은 촬영장 예약이 안 돼요, 다음 주로 미뤄요.", None),
        ("그건 취소됐어요.", None),
        ("아니요. 다음 주로 바꾸죠.", None),
        ("다음으로 넘어갈게요.", Some("2025-11-07")),
        ("네, 그럼 저는 예산 정리하겠습니다.", Some("2025-11-07")),
    ] {
        m.segments.truncate(1);
        m.segments.push(Segment {
            channel: None,
            start_ms: 4200,
            end_ms: 7800,
            text: reply.to_owned(),
        });
        let mut draft = parse_note_text(&input.to_string(), 0..2).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(2)]);
        assert_eq!(draft.notes.promises[0].due.as_deref(), expected, "{reply}");
    }
}

#[test]
fn missing_date_requires_the_same_explicit_deadline_on_the_task_and_acceptance() {
    let root = tempdir().unwrap();
    let s = service_with(root.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let line = "좋아요. 영상은 제가 금요일까지 찍어둘게요.";
    let task = "영상 금요일까지 촬영하기";
    for (text, what, expected) in [
        (line, task, Some("2025-11-07")),
        (
            "I'll send the report by Friday.",
            "Send report by Friday",
            Some("2025-11-07"),
        ),
        (
            "업체엔 다음 주 화요일까지 보낼게요.",
            "다음 주 화요일까지 발송",
            Some("2025-11-11"),
        ),
        (
            "영상은 수요일까지 찍어둘게요.",
            "영상 수요일까지 촬영",
            None,
        ),
        ("제가 월요일까지 드릴게요.", "월요일까지 전달", None),
        (line, "영상 다음 주 금요일까지 촬영", None),
        (line, "영상 촬영", None),
        ("금요일까지 될지 몰라요.", task, None),
        ("금요일까지 찍어둘까요?", task, None),
        ("일단 금요일까지 찍어둘게요. 아니, 취소요.", task, None),
        ("촬영은 못 해요. 금요일까지 다른 걸 할게요.", task, None),
        ("될 수 있으면 금요일까지 찍어둘게요.", task, None),
        ("금요일까지 부탁드려요. 사진은 제가 찍어둘게요.", task, None),
        ("금요일까지 보내겠다고 했었죠.", task, None),
        (
            "이번 주 금요일까지 어려워요. 다음 주 화요일까지 할게요.",
            task,
            None,
        ),
        ("I'll try to finish by Friday.", "finish by Friday", None),
        ("Could you finish by Friday?", "finish by Friday", None),
    ] {
        m.segments[0].text = text.to_owned();
        let data = json!({"title":"촬영","tldr":"촬영 일정","topics":[],"decisions":[],
            "promises":[{"who":"화자 1","what":what,"segment":0,"due":null,"dueSegment":null},
                {"who":"화자 1","what":what,"segment":0,"due":"2025-11-07","dueSegment":55},
                {"who":"화자 1","what":what,"segment":0,"due":null,"dueSegment":"bad"},
                {"who":"화자 1","what":what,"segment":0,"due":"null","dueSegment":"null"},
                {"who":"화자 1","what":what,"segment":0,"due":" "}]});
        let mut draft = parse_note_text(&data.to_string(), 0..1).unwrap();
        attribution(&mut draft, &m, &[Some(1)]);
        let items = &draft.notes.promises;
        // A date written as text for "none" is omitted like a real null.
        for i in [0, 3, 4] {
            assert_eq!(items[i].due.as_deref(), expected, "{text} / {what} / {i}");
        }
        assert!(
            items[1..3]
                .iter()
                .all(|p| p.due.is_none() && p.due_segment.is_none())
        );
    }
}

#[test]
fn direct_requests_with_a_topic_marker_or_polite_imperative_need_the_actual_acceptance() {
    let root = tempdir().unwrap();
    let s = service_with(root.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let base = m.segments[0].clone();
    for (request, reply, owner, expected) in [
        (
            "유리 씨, 대신 민호 씨는 신청 페이지 맡아줘요.",
            "네, 그건 할게요.",
            "민호",
            "민호",
        ),
        (
            "유리 씨, 대신 민호 씨는 신청 페이지 맡아줘요.",
            "네, 그건 할게요.",
            "유리",
            "화자 2",
        ),
        (
            "수아 씨가 주문해 줘요.",
            "네, 25개로 금요일에 발주 넣을게요.",
            "수아",
            "수아",
        ),
        (
            "예약은 지훈님이 맡아주세요.",
            "네, 제가 오늘 넣을게요.",
            "지훈",
            "지훈",
        ),
        (
            "수아 씨가 주문해 줘요.",
            "전 어려워요. 기획에 물어볼게요.",
            "수아",
            "화자 2",
        ),
        (
            "수아 씨가 주문해 줘요.",
            "다른 사람이 할게요.",
            "수아",
            "화자 2",
        ),
        (
            "수아 씨가 주문해 줘요.",
            "민호 님이 맡을게요.",
            "수아",
            "화자 2",
        ),
        (
            "수아 씨가 주문해 줘요.",
            "제가 대신 할게요.",
            "수아",
            "화자 2",
        ),
        (
            "수아 씨는 대신 참석해 주세요.",
            "네, 제가 할게요.",
            "수아",
            "수아",
        ),
        (
            "민호 씨는 아파서 유리 씨가 해주세요.",
            "네, 할게요.",
            "민호",
            "화자 2",
        ),
        (
            "유리 씨가 맡고 수아 씨가 준비해 주세요.",
            "제가 할게요.",
            "유리",
            "화자 2",
        ),
        (
            "유리 씨는 다음 주 휴가예요. 예산은 제가 맡아도 되죠?",
            "네, 할게요.",
            "유리",
            "화자 2",
        ),
    ] {
        m.segments = vec![
            Segment {
                text: request.into(),
                start_ms: 0,
                end_ms: 2500,
                ..base.clone()
            },
            Segment {
                text: reply.into(),
                start_ms: 2550,
                end_ms: 5800,
                ..base.clone()
            },
        ];
        let data = json!({"title":"업무","tldr":"업무 협의","topics":[],"decisions":[],
            "promises":[{"who":owner,"what":"업무 맡기","segment":1}]});
        let mut draft = parse_note_text(&data.to_string(), 0..2).unwrap();
        attribution(&mut draft, &m, &[Some(1), Some(2)]);
        assert_eq!(draft.notes.promises[0].who, expected, "{request} / {reply}");
    }
}

#[test]
fn a_request_by_name_cannot_overrule_how_a_voice_introduced_itself() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    let ask = "지훈 씨, 견적 부탁해요.";
    let yes = "네, 제가 할게요.";
    let jin = "Jin, could you send the notes?";
    let can = "I can do that.";
    for (intro, request, reply, voices, owner, listed, expected) in [
        (
            "저는 박민호입니다.",
            ask,
            yes,
            [3, 1, 3],
            "지훈",
            None,
            false,
        ),
        (
            "I'm Daniel.",
            jin,
            can,
            [3, 1, 3],
            "Jin",
            Some(("Daniel", 0)),
            false,
        ),
        // Someone else answers under the number of the person introduced.
        (
            "저는 김하윤입니다.",
            ask,
            yes,
            [1, 2, 1],
            "김하윤",
            None,
            false,
        ),
        (
            "I'm Mina.",
            jin,
            can,
            [1, 2, 1],
            "Mina",
            Some(("Jin", 1)),
            false,
        ),
        // The same person by a part of the name, by title, or stepping in.
        (
            "I'm Daniel Choi.",
            "Daniel, could you send the notes?",
            can,
            [3, 1, 3],
            "Daniel",
            Some(("Daniel Choi", 0)),
            true,
        ),
        (
            "I'm Daniel Choi.",
            "Daniel, could you send the notes?",
            can,
            [1, 2, 1],
            "Daniel Choi",
            Some(("Daniel", 1)),
            true,
        ),
        (
            "저는 박지훈입니다.",
            ask,
            yes,
            [3, 1, 3],
            "지훈",
            None,
            true,
        ),
        (
            "저는 박지훈입니다.",
            ask,
            yes,
            [3, 1, 3],
            "박지훈",
            None,
            true,
        ),
        (
            "저는 김하윤입니다.",
            "하윤 씨, 견적 부탁해요.",
            yes,
            [1, 2, 1],
            "김하윤",
            None,
            true,
        ),
        (
            "저는 김하윤입니다.",
            "팀장님, 견적 부탁해요.",
            yes,
            [1, 2, 1],
            "김하윤",
            None,
            true,
        ),
        (
            "저는 김하윤입니다.",
            ask,
            "제가 대신 할게요.",
            [1, 2, 1],
            "김하윤",
            None,
            true,
        ),
    ] {
        m.segments = [intro, request, reply]
            .map(|line| Segment {
                text: line.into(),
                ..template.clone()
            })
            .into();
        let people: Vec<Named> = listed
            .into_iter()
            .map(|(name, segment)| Named {
                name: name.into(),
                segment,
            })
            .collect();
        assert_eq!(
            identity::supported(&m, &voices.map(Some), 2, owner, &people),
            expected,
            "{intro} / {request} / {reply} / {owner}"
        );
    }
}

/// Two parts: the first turn is long enough that the second is sent alone.
fn two_parts(m: &mut Meeting, first: &str, second: &str) -> usize {
    let template = m.segments[0].clone();
    m.segments = [
        format!("{}{first}", "먼저 배경을 설명하겠습니다. ".repeat(250)),
        second.to_owned(),
    ]
    .map(|text| Segment {
        text,
        ..template.clone()
    })
    .into();
    prompt(m, 0..1, "", "", &[]).len() + 1
}

#[tokio::test]
async fn a_long_meeting_can_move_a_date_and_keep_the_turn_that_accepted_the_task() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.choice.date = "2025-11-05".into();
    let limit = two_parts(
        &mut m,
        "견적서는 제가 금요일까지 보낼게요.",
        "견적서는 다음 주 화요일까지 주시면 돼요.",
    );
    let moved =
        json!({"who":"화자 1","what":"견적서 발송","due":"2025-11-11","segment":0,"dueSegment":1});
    let unrelated =
        json!({"who":"화자 1","what":"회의실 예약","due":"2025-11-11","segment":0,"dueSegment":1});
    let repeated = json!({"who":"화자 1","what":"견적서 발송","due":"2025-11-07","segment":0});
    let undated = json!({"who":"화자 1","what":"견적서 발송","due":null,"segment":0});
    for (second, replaces, due, source) in [
        (&moved, json!([0]), "2025-11-11", Some(1)),
        (&moved, json!([]), "2025-11-11", Some(1)),
        (&unrelated, json!([0]), "2025-11-07", None),
        (&repeated, json!([]), "2025-11-07", None),
        (&repeated, json!([0]), "2025-11-07", None),
        (&undated, json!([]), "2025-11-07", None),
    ] {
        let replaces = &replaces;
        let draft = collect(&s, &m, ("", ""), "", limit, |text, indices| async move {
            let mut reply = json!({"title":"견적","tldr":"견적 일정","topics":[],"decisions":[],
                "promises":[{"who":"화자 1","what":"견적서 발송","due":"2025-11-07","segment":0}]});
            if indices.start > 0 {
                assert!(text.contains("Earlier draft JSON"));
                reply["promises"] = json!([second]);
                reply["replaces"] = json!({"promises":replaces});
            }
            parse_note_text(&reply.to_string(), indices)
        })
        .await
        .unwrap_or_else(|error| panic!("{second} {replaces}: {}", error.0));
        let [task] = draft.notes.promises.as_slice() else {
            panic!("{second} {replaces}: {}", draft.notes.promises.len());
        };
        assert_eq!(task.what, "견적서 발송");
        assert_eq!(task.due.as_deref(), Some(due), "{second} {replaces}");
        assert_eq!((task.segment, task.due_segment), (0, source), "{second}");
    }
    // A turn that no part covered is still not evidence.
    let invented = collect(&s, &m, ("", ""), "", limit, |_, indices| async move {
        let segment = if indices.start == 0 { 0 } else { 7 };
        parse_note_text(
            &json!({"title":"견적","tldr":"견적 일정","topics":[],"decisions":[],
                "promises":[{"who":"화자 1","what":"견적서 발송","segment":segment}]})
            .to_string(),
            indices,
        )
    })
    .await;
    assert!(invented.is_err());
}

#[tokio::test]
async fn a_number_alone_cannot_remove_a_decision_or_topic_from_an_earlier_part() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let limit = two_parts(
        &mut m,
        "15일에 출시하기로 했습니다.",
        "다른 안건은 없습니다.",
    );
    let draft = collect(&s, &m, ("", ""), "", limit, |_, indices| async move {
        let reply = if indices.start == 0 {
            json!({"title":"출시","tldr":"15일 출시","decisions":["15일에 출시"],
                "topics":[{"title":"출시","body":"15일에 출시"}],"promises":[]})
        } else {
            json!({"title":"출시","tldr":"다른 안건 없음","decisions":[],"topics":[],"promises":[],
                "replaces":{"decisions":[0],"topics":[0]}})
        };
        parse_note_text(&reply.to_string(), indices)
    })
    .await
    .unwrap();
    assert_eq!(draft.notes.decisions, ["15일에 출시"]);
    assert_eq!(draft.notes.topics.len(), 1);
}

#[tokio::test]
async fn every_part_of_a_long_meeting_is_written_in_the_language_of_the_whole() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    // The second part is in the other language and too long to fit in the first.
    for (first, second, korean) in [
        (
            "먼저 배경을 설명하겠습니다. ",
            "The vendor read the contract out loud in English.",
            true,
        ),
        (
            "Let me start with the background. ",
            "네, 그 일정은 그대로 갑니다.",
            false,
        ),
    ] {
        m.segments = [first.repeat(250), second.to_owned()]
            .map(|text| Segment {
                text,
                ..template.clone()
            })
            .into();
        let limit = prompt(&m, 0..1, "", "", &[]).len() + 1;
        let parts = std::cell::Cell::new(0);
        collect(&s, &m, ("", ""), "", limit, |text, indices| {
            parts.set(parts.get() + 1);
            assert_eq!(text.contains(KO_GUIDE), korean, "{second} {indices:?}");
            std::future::ready(parse_note_text(
                r#"{"title":"Terms","tldr":"Terms","topics":[],"decisions":[],"promises":[]}"#,
                indices,
            ))
        })
        .await
        .unwrap();
        assert_eq!(parts.get(), 2, "{second}");
    }
}

#[test]
fn a_stray_korean_word_does_not_turn_an_english_note_korean() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let template = m.segments[0].clone();
    for (lines, owner, local) in [
        (
            [
                "안녕하세요.",
                "Hi all, let's start with the launch.",
                "I will send the report.",
            ],
            "Speaker 1",
            false,
        ),
        (
            // English terms are long, so counting letters would misread this one.
            [
                "이번 sprint 에서 authentication module refactoring 하기로 했어요.",
                "네.",
                "제가 deploy 할게요.",
            ],
            "화자 1",
            true,
        ),
    ] {
        m.segments = lines
            .map(|line| Segment {
                text: line.into(),
                ..template.clone()
            })
            .into();
        let raw = json!({"title":"Launch","tldr":"Launch","topics":[],"decisions":[],
            "promises":[{"who":"Unknown","what":"Report","segment":2}]});
        let mut draft = parse_note_text(&raw.to_string(), 0..3).unwrap();
        attribution(&mut draft, &m, &[Some(1); 3]);
        assert_eq!(draft.notes.promises[0].who, owner);
        assert_eq!(
            prompt(&m, 0..3, "", "", &[]).contains(KO_GUIDE),
            local,
            "{}",
            lines[1]
        );
    }
}

fn service(path: &FsPath) -> MeetingsApp {
    service_with(path, share::Share::new(Arc::new(share::Offline)))
}
fn chatgpt() -> Value {
    json!({"instanceId":"codex","driver":"codex","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"chatgpt","subscriptionSharing":true},
        "supportedRuntimeModes":["approval-required","full-access"],
        "models":[{"slug":"gpt-metered","name":"GPT · API","isDefault":true},
            {"slug":"gpt-small","name":"GPT small"},
            {"slug":"gpt-everyday","name":"GPT everyday","isDefault":true}]})
}
fn claude() -> Value {
    json!({"instanceId":"claudeAgent","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"max"},
        "models":[{"slug":"claude-sonnet","name":"Sonnet","isDefault":true},
            {"slug":DEFAULT_NOTE_MODEL,"name":"Opus"}]})
}
fn api_key() -> Value {
    json!({"instanceId":"claude-api","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"apiKey"},
        "models":[{"slug":DEFAULT_NOTE_MODEL,"name":"Opus","isDefault":true}]})
}
fn signed_out() -> Value {
    json!({"instanceId":"codex","driver":"codex","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"unauthenticated"},"models":[{"slug":"gpt-6-luna","isDefault":true}]})
}

/// A recording whose transcript is saved, processed with these providers signed in.
async fn finish(s: &MeetingsApp, providers: Value) -> Meeting {
    *s.note_catalog.lock().unwrap() = Some(json!({"providers": providers}));
    s.set_model_call(|prompt| {
        assert!(prompt.contains("I will send the report."));
        Ok(json!({"title":"Report","tldr":"- It goes out.","topics":[],"decisions":[],"promises":[]})
            .to_string())
    });
    let mut m = fixture(s);
    m.notes = None;
    (m.provider, m.model) = (None, None);
    m.phase = Phase::Transcribing;
    s.save(&m).unwrap();
    run_job(s, &mut m, NotesRun::Automatic).await;
    s.get(m.id).unwrap()
}
fn outcomes(s: &MeetingsApp) -> Vec<String> {
    let events = s.meeting_events.lock().unwrap();
    let outcome = |line: &String| {
        let event: Value = serde_json::from_str(line.strip_prefix("chat-event ").unwrap()).unwrap();
        event["outcome"].as_str().unwrap().to_owned()
    };
    events.iter().map(outcome).collect()
}

#[tokio::test]
async fn someone_with_only_chatgpt_gets_notes_from_the_supported_subscription() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let m = finish(&s, json!([api_key(), chatgpt()])).await;
    assert!(m.phase == Phase::Complete, "{:?}", m.error);
    assert_eq!(m.provider.as_deref(), Some("codex"));
    // Not the usage-billed row, though the provider prefers that one too.
    assert_eq!(m.model.as_deref(), Some("gpt-everyday"));
    let note = m.notes.unwrap();
    assert_eq!(note.title, "Report");
    assert_eq!(note.writer_model.as_deref(), Some("gpt-everyday"));
    // Using what is connected is not a choice the person made.
    assert!(s.note_model().unwrap().is_none());
    assert_eq!(outcomes(&s), ["notes"]);
}

#[tokio::test]
async fn an_unranked_subscription_uses_its_first_unmetered_model() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let grok = json!({"instanceId":"grok","driver":"grok","enabled":true,"installed":true,
        "status":"ready","auth":{"status":"authenticated","type":"cached_token"},
        "models":[{"slug":"grok-other"}]});
    let m = finish(&s, json!([grok])).await;
    assert_eq!(m.provider.as_deref(), Some("grok"));
    assert_eq!(m.model.as_deref(), Some("grok-other"));
}

#[tokio::test]
async fn retry_prefers_another_instance_even_when_the_first_has_sonnet() {
    let mut anthropic = claude();
    anthropic["models"] = json!([
        {"slug":DEFAULT_NOTE_MODEL},
        {"slug":"claude-sonnet-5-6","isDefault":true}
    ]);
    let mut codex = chatgpt();
    codex["models"] = json!([{"slug":"gpt-6.2-sol","isDefault":true}]);
    for (providers, expected) in [
        (json!([anthropic, codex]), "gpt-6.2-sol"),
        (json!([anthropic]), "claude-sonnet-5-6"),
    ] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let routes = routes(&json!({"providers":providers}), None);
        let mut attempted = Vec::new();
        let (winner, ()) = try_routes(&s.chat, routes, |route| {
            attempted.push(route.model.model);
            std::future::ready(if attempted.len() == 1 {
                Err(NoteAttempt::Model(Failure(
                    "provider run ended without completion",
                )))
            } else {
                Ok(())
            })
        })
        .await
        .unwrap();
        assert_eq!(attempted, [DEFAULT_NOTE_MODEL, expected]);
        assert_eq!(winner.model.model, expected);
    }
}

#[tokio::test]
async fn local_failure_and_shutdown_do_not_try_another_model() {
    for closing in [false, true] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let routes = routes(&json!({"providers":[claude(), chatgpt()]}), None);
        let mut calls = 0;
        let result: std::result::Result<(_, ()), _> = try_routes(&s.chat, routes, |_| {
            calls += 1;
            std::future::ready(if closing {
                s.chat.engine_child.close();
                Err(NoteAttempt::Model(Failure("engine connection failed")))
            } else {
                Err(Failure("could not save the note").into())
            })
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }
}

#[tokio::test]
async fn the_usual_model_wins_wherever_it_is_connected() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let m = finish(&s, json!([chatgpt(), claude()])).await;
    assert_eq!(m.provider.as_deref(), Some("claudeAgent"));
    assert_eq!(m.model.as_deref(), Some(DEFAULT_NOTE_MODEL));
}

#[test]
fn automatic_routes_rank_connected_models_and_explicit_effort() {
    let mut codex = chatgpt();
    codex["models"] = json!([
        {"slug":"gpt-6-luna","isDefault":true},
        {"slug":"gpt-6.1-terra","capabilities":{"optionDescriptors":[
            {"id":"effort","type":"select","options":[{"id":"medium"}]}
        ]}},
        {"slug":"gpt-6.2-sol","capabilities":{"optionDescriptors":[
            {"id":"effort","type":"select","options":[{"id":"low"}]}
        ]}}
    ]);
    let mut anthropic = claude();
    anthropic["models"] = json!([{"slug":"claude-sonnet-5-6"}]);
    let catalog = json!({"providers":[codex, api_key(), anthropic]});
    let choices = routes(&catalog, None);
    assert_eq!(
        choices
            .iter()
            .map(|r| (r.model.model.as_str(), r.selection().reasoning))
            .collect::<Vec<_>>(),
        [
            ("claude-sonnet-5-6", None),
            ("gpt-6.2-sol", None),
            ("gpt-6.2-sol", Some("low".into())),
            ("gpt-6.1-terra", Some("medium".into())),
            ("gpt-6-luna", None),
        ]
    );
}

#[tokio::test]
async fn a_failed_later_part_starts_one_fresh_note_on_the_next_model() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempdir().unwrap();
    let s = service(dir.path());
    *s.note_catalog.lock().unwrap() = Some(json!({"providers":[claude(), chatgpt()]}));
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    s.set_model_call(move |prompt| {
        let attempt = seen.fetch_add(1, Ordering::SeqCst);
        if attempt == 1 {
            return Err(Failure("engine I/O failed"));
        }
        if attempt == 2 {
            assert!(!prompt.contains("Discard this summary"));
        }
        let title = if attempt == 0 {
            "Discard this title"
        } else {
            "Report"
        };
        let tldr = if attempt == 0 {
            "Discard this summary"
        } else {
            "Synthetic summary."
        };
        Ok(json!({"title":title,"tldr":tldr,"topics":[],"decisions":[],"promises":[]}).to_string())
    });
    let mut m = fixture(&s);
    m.notes = None;
    m.phase = Phase::Writing;
    m.segments[0].text = "Synthetic first part. ".repeat(3500);
    let mut second = m.segments[0].clone();
    second.start_ms = 2_000;
    second.end_ms = 3_000;
    second.text = "Synthetic second part. ".repeat(3500);
    m.segments.push(second);
    s.save(&m).unwrap();
    run_job(&s, &mut m, NotesRun::Automatic).await;
    let saved = s.get(m.id).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert_eq!(outcomes(&s), ["notes"]);
    assert_eq!(saved.model.as_deref(), Some("gpt-everyday"));
    let note = saved.notes.unwrap();
    assert_eq!(note.title, "Report");
    assert_eq!(note.writer_model.as_deref(), Some("gpt-everyday"));
}

#[tokio::test]
async fn without_any_ai_the_transcript_is_ready_and_says_what_to_do() {
    for providers in [json!([]), json!([signed_out(), api_key()])] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let m = finish(&s, providers).await;
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.next_step, Some(NextStep::ConnectAi));
        assert_eq!(m.error.as_deref(), Some(NOTES_NEED_AI));
        assert_eq!(m.segments.len(), 1);
        assert!(m.notes.is_none() && m.model.is_none());
        assert_eq!(outcomes(&s), ["transcript"]);
    }
}

#[tokio::test]
async fn a_saved_choice_that_is_unavailable_is_never_replaced() {
    for providers in [json!([claude()]), json!([])] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let path = s.dir.join("note-model.json");
        let choice = br#"{"provider":"codex","model":"gpt-6-luna"}"#;
        fs::write(&path, choice).unwrap();
        let m = finish(&s, providers).await;
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.next_step, Some(NextStep::ChooseModel));
        assert_eq!(m.error.as_deref(), Some(NOTE_MODEL_NOT_READY));
        assert!(m.notes.is_none() && m.model.is_none());
        assert_eq!(fs::read(path).unwrap(), choice);
    }
    // The same choice is used once its account is back.
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let choice = br#"{"provider":"codex","model":"gpt-small"}"#;
    fs::write(s.dir.join("note-model.json"), choice).unwrap();
    let m = finish(&s, json!([claude(), chatgpt()])).await;
    assert_eq!(m.model.as_deref(), Some("gpt-small"));
}

#[tokio::test]
async fn a_choice_that_cannot_be_read_asks_for_a_new_one() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    fs::write(s.dir.join("note-model.json"), b"{not json").unwrap();
    let m = finish(&s, json!([claude()])).await;
    assert!(m.phase == Phase::TranscriptReady);
    assert_eq!(m.next_step, Some(NextStep::ChooseModel));
}

#[tokio::test]
async fn sign_ins_the_engine_still_checks_are_waited_for() {
    let mut starting = claude();
    starting["auth"] = json!({"status":"unknown"});
    starting["status"] = json!("checking");
    let round = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let n = round.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let providers = match n {
            0..20 => json!([chatgpt(), starting]),
            _ => json!([chatgpt(), claude()]),
        };
        async move { Ok(json!({"providers": providers})) }
    };
    assert_eq!(
        route(None, false, read).await.unwrap()[0].model.model,
        DEFAULT_NOTE_MODEL
    );
    // One that never answers does not hold the notes back for good.
    let read = || async { Ok(json!({"providers":[starting, chatgpt()]})) };
    assert_eq!(
        route(None, false, read).await.unwrap()[0].model.model,
        "gpt-everyday"
    );
}

#[tokio::test]
async fn an_engine_problem_can_be_retried_and_its_text_stays_out_of_the_recording() {
    let read = || async { Err(Failure("Provider said: I will send the report.")) };
    let stopped = route(None, false, read).await.unwrap_err();
    assert_eq!(stopped.step, NextStep::TryAgain);
    assert_eq!(stopped.reason, NOTES_NOT_WRITTEN);
    assert_eq!(stopped.log, "the AI provider reported an error");
    let known = no_answer(Failure("engine startup timed out"));
    assert_eq!(known.log, "engine startup timed out");
}

#[tokio::test]
async fn a_recording_stuck_as_failed_opens_with_its_transcript_and_is_not_rewritten() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let mut m = fixture(&s);
    m.notes = None;
    m.phase = Phase::Failed;
    m.error =
        Some("Select a signed-in subscription or explicitly choose a usage-billed model".into());
    let mut file = json!(m);
    file.as_object_mut().unwrap().remove("nextStep");
    let path = s.folder(m.id).join("meeting.json");
    fs::write(&path, file.to_string()).unwrap();
    // One without a transcript did fail.
    let mut empty = fixture(&s);
    (empty.notes, empty.phase) = (None, Phase::Failed);
    empty.segments = vec![];
    s.save(&empty).unwrap();
    let before = fs::read(&path).unwrap();

    let _router = router(s.chat.clone()).unwrap();
    let Json(shown) = detail(State(s.clone()), Path(m.id), None).await.unwrap();
    assert_eq!(shown["meeting"]["phase"], "transcriptReady");
    assert_eq!(shown["meeting"]["nextStep"], "tryAgain");
    let Json(rows) = list(State(s.clone())).await.unwrap();
    let phase = |id: Uuid| {
        let rows = rows["meetings"].as_array().unwrap();
        rows.iter().find(|r| r["id"] == json!(id)).unwrap()["phase"].clone()
    };
    assert_eq!(phase(m.id), "transcriptReady");
    assert_eq!(phase(empty.id), "failed");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(s.meeting_events.lock().unwrap().is_empty());
}

#[test]
fn m3_namesake_in_the_room_keeps_both_sides_of_promises_off_the_owner() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    let settings = dir.path().join("meetings");
    fs::create_dir_all(&settings).unwrap();
    fs::write(
        settings.join("preferences.json"),
        r#"{"ownerName":"Jordan Lee"}"#,
    )
    .unwrap();
    let owner = &s.chat.memory.owner;
    let names = super::super::super::people_identity::owner_names(&s.chat);
    assert_eq!(
        &s.chat
            .memory
            .person(&names, "Jordan Lee", None, None)
            .unwrap()
            .id,
        owner
    );
    m.participants = Some(
        serde_json::from_value(json!([
            {"name":"Jordan Lee","source":"calendar","email":"jordan@other.example"}
        ]))
        .unwrap(),
    );
    let promises = &mut m.notes.as_mut().unwrap().promises;
    promises[0].who = "Jordan Lee".into();
    let mut second = promises[0].clone();
    second.who = "Alex".into();
    second.beneficiary = Some("Jordan Lee".into());
    second.what = "Check the draft".into();
    promises.push(second);
    persist(&s, &mut m).unwrap();
    let attendee = m.participants.unwrap()[0].person_id.clone().unwrap();
    assert_ne!(&attendee, owner);
    assert_eq!(s.brain().list_promises(Some(&attendee)).unwrap().len(), 2);
    assert!(s.brain().list_promises(Some(owner)).unwrap().is_empty());
}

#[test]
fn m4_a_new_ambiguous_chat_mention_cannot_replay_the_joined_page() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let memory = &s.chat.memory;
    let mut m = fixture(&s);
    let source = recording_event(&s, &m).unwrap().id;
    let short = memory.person(&[], "Mina", None, None).unwrap();
    let full = memory
        .person(
            &[],
            "Mina Park",
            Some("first@example.test"),
            Some(arca_brain::MeetingPerson {
                saved: None,
                row: "a",
                event: &source,
                at: m.created_at,
            }),
        )
        .unwrap();
    s.brain()
        .merge_entities(&commit("join", "join"), &short.id, &full.id, &source)
        .unwrap();
    assert_eq!(memory.person(&[], "Mina", None, None).unwrap(), full);
    m.participants = Some(
        serde_json::from_value(json!([
            {"name":"Mina","source":"calendar","email":"other@example.test"}
        ]))
        .unwrap(),
    );
    // A different meeting supplies evidence against the confirmed name.
    m.id = Uuid::new_v4();
    persist(&s, &mut m).unwrap();
    let other = m.participants.unwrap()[0].person_id.clone().unwrap();
    assert_ne!(other, full.id);
    assert_eq!(s.brain().list_promises(None).unwrap()[0].promisor_id, other);
    let new = memory.person(&[], "Mina", None, None).unwrap();
    assert_ne!(new.id, other);
    assert_ne!(new, full);
    assert_eq!(memory.person(&[], "Mina", None, None).unwrap(), new);
}

#[test]
fn same_name_attendees_require_one_known_canonical_page() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.participants = Some(
        serde_json::from_value(json!([
            {"name":"Jordan","source":"calendar","email":"one@example.test"},
            {"name":"Jordan","source":"calendar","email":"two@example.test"}
        ]))
        .unwrap(),
    );
    link_participants(&s, &mut m).unwrap();
    let source = recording_event(&s, &m).unwrap();
    let rows = m.participants.as_mut().unwrap();
    let first = rows[0].person_id.as_ref().unwrap();
    let second = rows[1].person_id.as_ref().unwrap();
    assert!(matches!(
        attendee_id(&s, rows, "Jordan").unwrap(),
        Attendee::Ambiguous
    ));
    s.brain()
        .merge_entities(&commit("join", "join"), first, second, &source.id)
        .unwrap();
    assert!(matches!(
        attendee_id(&s, rows, "Jordan").unwrap(),
        Attendee::Known(id) if &id == second
    ));
    rows[0].person_id = None;
    assert!(matches!(
        attendee_id(&s, rows, "Jordan").unwrap(),
        Attendee::Ambiguous
    ));
}

#[test]
fn roster_name_order_and_given_names_protect_both_promise_sides() {
    for (owner, mention, present) in [
        ("Dana Shin", "Shin Dana", true),
        ("Dana Shin", "Dana", true),
        ("박서연", "서연", true),
        ("박 서연", "서연 박", true),
        ("Dana Shin", "Shin Dana", false),
        ("박 서연", "서연 박", false),
    ] {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let settings = dir.path().join("meetings");
        fs::create_dir_all(&settings).unwrap();
        fs::write(
            settings.join("preferences.json"),
            json!({"ownerName":owner}).to_string(),
        )
        .unwrap();
        let mut m = fixture(&s);
        m.participants = present.then(|| {
            serde_json::from_value(json!([
                {"name":owner,"source":"calendar","email":"guest@other.test"}
            ]))
            .unwrap()
        });
        let promises = &mut m.notes.as_mut().unwrap().promises;
        promises[0].who = mention.into();
        promises[0].beneficiary = Some("Alex".into());
        let mut other = promises[0].clone();
        other.who = "Alex".into();
        other.beneficiary = Some(mention.into());
        other.what = "Confirm delivery".into();
        promises.push(other);
        persist(&s, &mut m).unwrap();
        let id = if present {
            let guest = m.participants.as_ref().unwrap()[0]
                .person_id
                .as_ref()
                .unwrap();
            assert_ne!(guest, &s.chat.memory.owner);
            guest
        } else {
            &s.chat.memory.owner
        };
        let rows = s.brain().list_promises(Some(id)).unwrap();
        assert_eq!(rows.len(), 2, "{owner}/{mention}");
        assert!(rows.iter().any(|p| p.promisor_id == *id));
        assert!(rows.iter().any(|p| p.beneficiary_id == *id));
    }
}

#[test]
fn note_name_priority_table_checks_both_promise_sides() {
    use Expected::*;
    enum Expected {
        Guest(usize),
        Owner,
        Ambiguous,
        Directory,
        New,
    }
    let other = "Robin Fox";
    for (room, mention, owner, expected) in [
        ("Dana Lee|Dana", "Dana Lee", other, Guest(0)),
        ("Dana Lee|Dana", "Dana", other, Guest(1)),
        ("김민수|민수", "김민수", other, Guest(0)),
        ("김민수|민수", "민수", other, Guest(1)),
        ("Dana Lee|Dana Kim", "Dana", other, Ambiguous),
        ("Dana Lee|Lee Dana", "Dana Lee", "Dana Lee", Ambiguous),
        ("Dana Lee", "Dana", other, Guest(0)),
        ("Dana", "Dana Lee", other, Guest(0)),
        ("민성", "김민성", other, Guest(0)),
        ("Dana Lee", "Dana", "Dana Shin", Ambiguous),
        ("김민성", "민성", "박민성", Ambiguous),
        ("Dana=Dana Kim", "Dana Lee", other, New),
        ("Dana=Dana Kim", "Dana Kim", other, Guest(0)),
        ("Dana=Dana Kim", "Dana Kim CEO", other, Guest(0)),
        ("민성=김민성", "박민성", other, New),
        ("민성=김민성", "김민성", other, Guest(0)),
        ("Dana=Dana Kim|Dana", "Dana Lee", other, Guest(1)),
        ("Dana~Dana Kim", "Dana Lee", other, New),
        ("Dana~expired:Dana Kim", "Dana Lee", other, Guest(0)),
        ("Dana~Dana Kim", "Dana Kim CEO", other, Guest(0)),
        ("Dana", "Dana Shin", "Dana Shin", Owner),
        ("민성", "박민성", "박민성", Owner),
        ("Dana Shin", "Dana Shin", "Dana Shin", Guest(0)),
        ("Dana Shin", "Shin Dana", "Dana Shin", Guest(0)),
        ("Dana Shin", "Dana", "Dana Shin", Guest(0)),
        ("Taylor", "Shin Dana", "Dana Shin", Owner),
        ("Dana Lee|Dana", "Dana Lee CEO", other, Guest(0)),
        ("Dana Lee|Dana", "LEE dana", other, Guest(0)),
        ("김민수", "민수 팀장님", other, Guest(0)),
        ("José García", "José", other, Guest(0)),
        ("Lee, Dana", "Dana", other, Guest(0)),
        ("Shin Dana", "Dana", "Dana Shin", Guest(0)),
        ("박 민성", "민성", "박민성", Guest(0)),
        ("Dana", "Shin Dana CEO", "Dana Shin", Owner),
        ("김민수", "민수", other, Guest(0)),
        ("Dana Lee", "Dana", other, Directory),
        ("Dana", "Dana Lee", other, Directory),
    ] {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let settings = dir.path().join("meetings");
        fs::create_dir_all(&settings).unwrap();
        fs::write(
            settings.join("preferences.json"),
            json!({"ownerName":owner}).to_string(),
        )
        .unwrap();
        let mut m = fixture(&s);
        let directory = matches!(expected, Directory)
            .then(|| s.chat.memory.person(&[], mention, None, None).unwrap().id);
        // A row may already have a saved display name (=) or name alias (~).
        m.participants = Some(
            room.split('|')
                .enumerate()
                .map(|(index, row)| {
                    let name = row.split(['=', '~']).next().unwrap();
                    let mut participant: Participant = serde_json::from_value(json!({
                        "name":name,"source":"calendar","email":format!("guest{index}@other.test")
                    }))
                    .unwrap();
                    if let Some((_, display)) = row.split_once('=') {
                        participant.person_id =
                            Some(s.chat.memory.person(&[], display, None, None).unwrap().id);
                    }
                    if let Some((_, alias)) = row.split_once('~') {
                        let valid_to = alias.starts_with("expired:").then_some(1);
                        let alias = alias.strip_prefix("expired:").unwrap_or(alias);
                        let page = s.chat.memory.person(&[], name, None, None).unwrap();
                        let source = recording_event(&s, &m).unwrap();
                        s.brain()
                            .add_alias(
                                &commit("alias", alias),
                                &page.id,
                                arca_brain::NewAlias {
                                    kind: arca_brain::AliasKind::Name,
                                    namespace: "local".into(),
                                    lookup_key: alias.into(),
                                    verified: false,
                                    valid_from: 0,
                                    valid_to,
                                },
                                &source.id,
                            )
                            .unwrap();
                        participant.person_id = Some(page.id);
                    }
                    participant
                })
                .collect(),
        );
        let promises = &mut m.notes.as_mut().unwrap().promises;
        promises[0].who = mention.into();
        promises[0].beneficiary = Some("Alex".into());
        let mut second = promises[0].clone();
        second.who = "Alex".into();
        second.beneficiary = Some(mention.into());
        second.what = "Confirm delivery".into();
        promises.push(second);
        persist(&s, &mut m).unwrap();
        let id = match expected {
            Guest(i) => {
                let id = m.participants.as_ref().unwrap()[i]
                    .person_id
                    .clone()
                    .unwrap();
                assert_ne!(id, s.chat.memory.owner);
                id
            }
            Owner => s.chat.memory.owner.clone(),
            Ambiguous => participants_topic(s.brain(), m.id).unwrap(),
            Directory => directory.unwrap(),
            New => {
                let page = s
                    .brain()
                    .list_people()
                    .unwrap()
                    .into_iter()
                    .find(|p| p.display_name == mention)
                    .unwrap_or_else(|| panic!("missing new page for {room} / {mention}"));
                assert_ne!(page.id, s.chat.memory.owner);
                assert!(
                    m.participants
                        .as_ref()
                        .unwrap()
                        .iter()
                        .all(|p| p.person_id.as_ref() != Some(&page.id))
                );
                page.id
            }
        };
        let rows = s.brain().list_promises(Some(&id)).unwrap();
        assert_eq!(rows.len(), 2, "{room} / {mention} / {owner}");
        assert!(
            rows.iter()
                .any(|p| p.promisor_id == id && p.action != "Confirm delivery")
        );
        assert!(
            rows.iter()
                .any(|p| p.beneficiary_id == id && p.action == "Confirm delivery")
        );
    }
}

#[tokio::test]
async fn a_generated_note_says_at_once_that_memory_is_owed_its_decisions() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let mut m = fixture(&s);
    m.notes = None;
    let context = Context::load(&s, &m).await.unwrap();
    let raw = r#"{"title":"Plan","tldr":"Summary","decisions":["We decided to wait."],"topics":[],"promises":[]}"#;
    let draft = parse_note_text(raw, 0..1).unwrap();
    keep(&s, &mut m, &context, draft).unwrap();
    // The first save of the draft failed; the error handler's save went through.
    m.phase = Phase::Failed;
    s.save(&m).unwrap();
    let _router = router(s.chat.clone()).unwrap();
    let decisions = &s.chat.memory.index_json().unwrap()["decisions"];
    assert_eq!(decisions.as_array().unwrap().len(), 1);
    assert_eq!(decisions[0]["value"], "We decided to wait.");
}

const PRIVATE_PROVIDER_ERROR: &str = "Provider allowance exhausted: sample private detail";

fn note_engine() -> (
    crate::desktop_chat::agent_loop::fixture::Fixture,
    MeetingsApp,
    Meeting,
) {
    use crate::desktop_chat::agent_loop::fixture::Fixture;
    use crate::desktop_chat::meetings::tests::service_with_chat;

    let mut codex = chatgpt();
    codex["models"] = json!([{"slug":"gpt-6.2-sol","isDefault":true}]);
    let mut anthropic = claude();
    anthropic["models"][1]["capabilities"] = json!({"optionDescriptors":[{
        "id":"effort","type":"select","options":[{"id":"low"}]
    }]});
    let engine = Fixture::new(json!([anthropic, codex]));
    let s = service_with_chat(
        engine.s.clone(),
        share::Share::new(Arc::new(share::Offline)),
    );
    let mut m = fixture(&s);
    m.notes = None;
    (m.provider, m.model) = (None, None);
    m.phase = Phase::Writing;
    s.save(&m).unwrap();
    (engine, s, m)
}

fn model_reply() -> Value {
    json!({"when":"I will send the report.","reply":json!({
        "title":"Report","tldr":"- It goes out.","topics":[],"decisions":[],"promises":[]
    }).to_string()})
}

#[tokio::test]
async fn engine_rejections_fall_back_once_and_save_the_actual_writer() {
    for boundary in ["orchestration.launchThread", "message.dispatch", "run"] {
        let (engine, s, mut m) = note_engine();
        if boundary == "run" {
            engine.rules(
                json!([{"when":"I will send the report.","provider":"claudeAgent",
                "fail":PRIVATE_PROVIDER_ERROR}, model_reply()]),
            );
        } else {
            engine.set(
                "reject",
                json!([{"kind":boundary,"provider":"claudeAgent",
                "message":PRIVATE_PROVIDER_ERROR}]),
            );
            engine.rules(json!([model_reply()]));
        }
        run_job(&s, &mut m, NotesRun::Automatic).await;
        let saved = s.get(m.id).unwrap();
        assert!(
            saved.phase == Phase::Complete,
            "{boundary}: {:?}",
            saved.error
        );
        assert_eq!(saved.provider.as_deref(), Some("codex"));
        assert_eq!(
            saved.notes.unwrap().writer_model.as_deref(),
            Some("gpt-6.2-sol")
        );
        assert_eq!(outcomes(&s), ["notes"]);
        let launches = engine.requests("orchestration.launchThread");
        assert_eq!(launches.len(), 2);
        assert_eq!(launches[0]["modelSelection"]["instanceId"], "claudeAgent");
        assert_eq!(launches[1]["modelSelection"]["instanceId"], "codex");
        let sends = engine.requests("orchestration.dispatchCommand");
        let sends: Vec<_> = sends
            .iter()
            .filter(|row| row["type"] == "message.dispatch")
            .collect();
        assert_eq!(
            sends.len(),
            if boundary == "orchestration.launchThread" {
                1
            } else {
                2
            }
        );
        assert!(
            !serde_json::to_string(&m)
                .unwrap()
                .contains(PRIVATE_PROVIDER_ERROR)
        );
    }
}

#[tokio::test]
async fn two_engine_rejections_keep_the_transcript_and_allow_a_new_note_attempt() {
    let (engine, s, mut m) = note_engine();
    engine.set(
        "reject",
        json!(["claudeAgent", "codex"].map(|provider| json!({
            "kind":"message.dispatch","provider":provider,"message":PRIVATE_PROVIDER_ERROR
        }))),
    );
    run_job(&s, &mut m, NotesRun::Automatic).await;
    let mut saved = s.get(m.id).unwrap();
    assert!(saved.phase == Phase::TranscriptReady);
    assert_eq!(saved.next_step, Some(NextStep::TryAgain));
    assert_eq!(saved.error.as_deref(), Some(NOTES_NOT_WRITTEN));
    assert_eq!(saved.segments[0].text, "I will send the report.");
    assert!(saved.notes.is_none());
    assert_eq!(engine.requests("orchestration.launchThread").len(), 2);
    assert_eq!(outcomes(&s), ["transcript"]);
    engine.set("reject", json!([]));
    engine.rules(json!([model_reply()]));
    run_job(&s, &mut saved, NotesRun::Automatic).await;
    let saved = s.get(m.id).unwrap();
    assert!(saved.phase == Phase::Complete);
    assert_eq!(
        saved.notes.unwrap().writer_model.as_deref(),
        Some(DEFAULT_NOTE_MODEL)
    );
    assert_eq!(outcomes(&s), ["transcript", "notes"]);
}

#[tokio::test]
async fn local_shutdown_or_calendar_change_stops_before_note_dispatch() {
    for closing in [false, true] {
        let (engine, s, mut m) = note_engine();
        engine.set("holdSubscribe", json!("send-note"));
        let mut context = Context::load(&s, &m).await.unwrap();
        context.event = Some(json!({"source":"MACCALENDAR","choice":null}));
        context.check(&s.chat).unwrap();
        let change = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while !engine.dir.path().join("entered-send-note").exists() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("note subscribes to its first thread");
            if closing {
                s.chat.engine_child.close();
            } else {
                fs::write(
                    engine.dir.path().join("calendar-choices.json"),
                    json!({
                        "MACCALENDAR":{"id":null,"generation":uuid::Uuid::new_v4(),"name":null}
                    })
                    .to_string(),
                )
                .unwrap();
                assert!(context.check(&s.chat).is_err());
            }
            fs::write(engine.dir.path().join("send-note"), "").unwrap();
        };
        let (result, ()) = tokio::join!(generate(&s, &mut m, None, &context), change);
        assert!(result.is_err());
        assert!(m.notes.is_none());
        assert_eq!(engine.requests("orchestration.launchThread").len(), 1);
        assert!(
            engine
                .requests("orchestration.dispatchCommand")
                .iter()
                .all(|row| row["type"] != "message.dispatch")
        );
    }
}

#[test]
fn a_later_correction_or_a_part_without_topics_drops_the_longer_topics() {
    let part = |replaces: Value, longer: bool| {
        let mut draft = parse_note_text(
            &json!({"title":"Plan","tldr":"A plan.","topics":[],"decisions":[],"promises":[],
                "replaces":replaces})
            .to_string(),
            0..1,
        )
        .unwrap();
        let topic = json!({"title":"Budget","body":"40"});
        draft.additional_topics = longer.then(|| vec![serde_json::from_value(topic).unwrap()]);
        draft
    };
    for (replaces, longer, kept) in [
        (json!({}), true, true),
        (json!({}), false, false),
        (json!({"decisions":[0]}), true, false),
    ] {
        let mut collected = Some(part(json!({}), true));
        append(&mut collected, part(replaces, longer));
        assert_eq!(collected.unwrap().additional_topics.is_some(), kept);
    }
}
