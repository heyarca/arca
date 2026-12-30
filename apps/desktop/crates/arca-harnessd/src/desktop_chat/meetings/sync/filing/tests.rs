use super::super::tests::{get, request, upload};
use super::*;
use crate::desktop_chat::{meetings::tests::service_with, todos::StateAction};
use tempfile::{TempDir, tempdir};

const REPORT: &str = "11111111-1111-4111-8111-111111111111";
const CONTRACT: &str = "22222222-2222-4222-8222-222222222222";
const ROOM: &str = "33333333-3333-4333-8333-333333333333";

/// A Mac that knows the owner as 박민성 and has met this phone before.
async fn mac() -> (MeetingsApp, TempDir) {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let _ = set_settings(State(s.clone()), Json(json!({"ownerName":"박민성"})))
        .await
        .unwrap();
    request(&s, json!({"op":"list"})).await;
    (s, dir)
}

fn items() -> Vec<Value> {
    vec![
        json!({"id":REPORT,"text":"견적서 보내기","assigneeName":"민성","dueDay":"2026-12-28",
            "dueText":"2026-12-28","evidence":[2.0],"needsOwner":false}),
        json!({"id":CONTRACT,"text":"계약서 검토","assigneeName":"김대표","evidence":[9.0]}),
        json!({"id":ROOM,"text":"회의실 예약"}),
    ]
}

/// What the iPhone uploads for a recording that ended `age` ms ago.
fn recording(age: i64, items: &[Value]) -> Value {
    let created = now() - age - 60_000;
    json!({"uid":Uuid::new_v4().to_string().to_uppercase(),"title":"주간 회의","createdAt":created,
        "updatedAt":created,"stateRaw":"ready","sourceRaw":"voiceMemo","duration":60.0,
        "participants":[{"name":"김대표","origin":"typed"}],
        "segments":[
            {"text":"견적서는 제가 보낼게요.","start":1.5,"end":6.0,"channelRaw":"microphone","speakerKey":"박민성","isFinal":true},
            {"text":"계약서는 제가 볼게요.","start":8.0,"end":12.0,"channelRaw":"microphone","speakerKey":"김대표","isFinal":true}],
        "summaryMarkdown":"- 견적서를 보내기로 했다.",
        "actionItemsJSON":actions_wire::encode(items)})
}

/// Uploads over whatever this Mac has and returns the recording as the phone would read it.
async fn put(s: &MeetingsApp, wire: &Value) -> Value {
    let rows = request(s, json!({"op":"list"})).await["rows"].clone();
    let rows = rows.as_array().unwrap();
    let base = rows.iter().find(|r| r["uid"] == wire["uid"]);
    let base = base.map_or(Value::Null, |r| r["rev"].clone());
    let reply = upload(s, &wire["uid"], &base, wire).await;
    assert!(reply["rev"].is_string(), "{reply}");
    let rows = request(s, json!({"op":"list"})).await["rows"].clone();
    let row = rows.as_array().unwrap().iter();
    let row = row.clone().find(|r| r["uid"] == wire["uid"]).unwrap();
    assert_eq!(row["rev"], reply["rev"], "the phone would fetch it again");
    get(s, row).await
}
fn with(mut wire: Value, items: &[Value]) -> Value {
    wire[actions_wire::KEY] = actions_wire::encode(items);
    wire
}
fn sent(wire: &Value) -> Vec<Value> {
    actions_wire::decode(&wire[actions_wire::KEY]).unwrap()
}
fn ledger_rows(s: &MeetingsApp) -> Vec<(String, String, Option<String>)> {
    let mut rows: Vec<_> = s.brain().list_promises(None).unwrap();
    rows.sort_by(|a, b| (&a.action, a.seq).cmp(&(&b.action, b.seq)));
    // Every recording in these fixtures has multiple voices. The owner's name
    // or a blank assignee alone no longer makes any of its items theirs.
    let reviews = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    for p in &rows {
        assert_eq!(
            s.brain().get_entity(&p.promisor_id).unwrap().display_name,
            "Unassigned"
        );
        if p.status == PromiseStatus::Open {
            assert!(reviews.iter().any(|r| r.target_id == p.id));
        }
    }
    rows.into_iter()
        .map(|p| (p.action, p.status.as_str().to_owned(), p.due_local_date))
        .collect()
}
fn row(action: &str, status: &str, due: Option<&str>) -> (String, String, Option<String>) {
    (action.into(), status.into(), due.map(str::to_owned))
}
fn outcomes(s: &MeetingsApp) -> Vec<String> {
    let events = s.meeting_events.lock().unwrap();
    let events = events.iter().map(|line| {
        let line = line.strip_prefix("chat-event ").unwrap();
        let event: Value = serde_json::from_str(line).unwrap();
        event["outcome"].as_str().unwrap().to_owned()
    });
    events.collect()
}

#[tokio::test]
async fn a_phone_recording_synced_twice_and_then_edited_keeps_one_promise_per_item() {
    let (s, _dir) = mac().await;
    let wire = recording(0, &items());
    let shown = put(&s, &wire).await;
    let first = [
        row("견적서 보내기", "open", Some("2026-12-28")),
        row("회의실 예약", "open", None),
    ];
    assert_eq!(ledger_rows(&s), first);
    assert_eq!(
        sent(&shown),
        items(),
        "the phone's list comes back as it was"
    );
    let quote = s.brain().list_promises(None).unwrap();
    let quote = quote.iter().find(|p| p.action == "견적서 보내기").unwrap();
    let said = SourceSpan::Audio {
        start_ms: 1500,
        end_ms: 6000,
    };
    assert_eq!(quote.source_span, said);

    // Again, and again after a crash that lost the receipts before they were saved.
    put(&s, &shown).await;
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let path = s.folder(id).join("meeting.json");
    let mut file: Value = read(&path).unwrap();
    let receipts = file["relay"]
        .as_object_mut()
        .unwrap()
        .remove("filed")
        .unwrap();
    write(&path, &file).unwrap();
    let mut m = s.get(id).unwrap();
    file_again(&s, &mut m);
    assert_eq!(ledger_rows(&s), first);
    assert_eq!(json!(m.relay.as_ref().unwrap().filed), receipts);
    s.save(&m).unwrap();

    // The phone rewords one, moves its deadline, and takes a task over from 김대표.
    let mut edited = items();
    edited[0]["text"] = json!("수정한 견적서 보내기");
    edited[0]["dueDay"] = json!("2026-12-30");
    edited[0]["dueText"] = json!("2026-12-30");
    edited[1]["assigneeName"] = json!("나");
    let shown = put(&s, &with(shown, &edited)).await;
    assert_eq!(sent(&shown), edited);
    assert_eq!(
        ledger_rows(&s),
        [
            row("계약서 검토", "open", None),
            row("수정한 견적서 보내기", "open", Some("2026-12-30")),
            row("회의실 예약", "open", None),
        ]
    );
    let same = s.brain().list_promises(None).unwrap();
    assert!(
        same.iter()
            .any(|p| p.id == quote.id && p.due_local_date.as_deref() == Some("2026-12-30"))
    );

    // It gives one away and deletes one: both leave the open promises.
    let mut fewer = edited.clone();
    fewer[0]["assigneeName"] = json!("김대표");
    fewer.pop();
    let shown = put(&s, &with(shown, &fewer)).await;
    assert_eq!(
        ledger_rows(&s),
        [
            row("계약서 검토", "open", None),
            row("수정한 견적서 보내기", "discarded", Some("2026-12-30")),
            row("회의실 예약", "discarded", None),
        ]
    );
    // Taken back, it is owed again.
    fewer[0]["assigneeName"] = json!("민성");
    put(&s, &with(shown, &fewer)).await;
    let open = ledger_rows(&s);
    let open: Vec<_> = open.iter().filter(|r| r.1 == "open").collect();
    assert_eq!(open.len(), 2);
    assert_eq!(
        *open[1],
        row("수정한 견적서 보내기", "open", Some("2026-12-30"))
    );
}

fn file_again(s: &MeetingsApp, m: &mut Meeting) {
    file(s, m).unwrap();
}

#[tokio::test]
async fn a_still_filed_phone_item_replaces_a_discarded_receipt() {
    let (s, _dir) = mac().await;
    let shown = put(&s, &recording(0, &items()[..1])).await;
    let id = Uuid::parse_str(shown["uid"].as_str().unwrap()).unwrap();
    let mut meeting = s.get(id).unwrap();
    let receipt = meeting.relay.as_ref().unwrap().filed.as_ref().unwrap()
        [&Uuid::parse_str(REPORT).unwrap()]
        .receipt
        .clone();
    let brain = s.brain();
    let promise = brain
        .list_promises(None)
        .unwrap()
        .into_iter()
        .find(|row| row.id == receipt)
        .unwrap();
    brain
        .discard_promise(
            &notes::commit("discard-from-mac", &receipt),
            &receipt,
            promise.seq,
        )
        .unwrap();

    file_again(&s, &mut meeting);
    let replacement = &meeting.relay.as_ref().unwrap().filed.as_ref().unwrap()
        [&Uuid::parse_str(REPORT).unwrap()]
        .receipt;
    assert_ne!(replacement, &receipt);
    assert!(
        brain
            .list_promises(None)
            .unwrap()
            .iter()
            .any(|row| &row.id == replacement && row.status == PromiseStatus::Open)
    );
}

#[tokio::test]
async fn a_change_on_the_mac_reaches_the_phone_and_a_closed_promise_never_blocks_it() {
    let (s, _dir) = mac().await;
    let shown = put(&s, &recording(0, &items())).await;
    let id = Uuid::parse_str(shown["uid"].as_str().unwrap()).unwrap();
    let find = |action: &str| {
        let rows = s.brain().list_promises(None).unwrap();
        rows.into_iter().find(|p| p.action == action).unwrap()
    };
    let quote = find("견적서 보내기");
    let input = json!({"receipt":quote.id,"due":"2027-01-04","expectedSeq":quote.seq,"editId":"e"});
    let input = Json(serde_json::from_value(input).unwrap());
    let _ = promises::edit_due(State(s.clone()), Path(id), None, input)
        .await
        .unwrap();
    let rows = request(&s, json!({"op":"list"})).await["rows"].clone();
    let shown = get(&s, &rows[0]).await;
    assert_eq!(sent(&shown)[0]["dueDay"], "2027-01-04");

    let done = s.chat.memory.set_todo_state(&quote.id, &StateAction::Done);
    assert!(done.is_ok());
    let mut edited = sent(&shown);
    edited[0]["text"] = json!("견적서 다시 보내기");
    edited[0]["dueDay"] = json!("2027-01-08");
    let shown = put(&s, &with(shown, &edited)).await;
    // The phone keeps its edit, and what is done stays done as it was.
    assert_eq!(sent(&shown), edited);
    let after = find("견적서 보내기");
    assert_eq!((after.id, after.status), (quote.id, PromiseStatus::Done));
    assert_eq!(ledger_rows(&s).len(), 2);
}

#[tokio::test]
async fn a_finished_phone_recording_is_announced_once_with_its_items_filed() {
    let (s, _dir) = mac().await;
    // The phone can send the transcript first and the notes when they are written.
    let whole = recording(0, &items());
    let mut early = whole.clone();
    early.as_object_mut().unwrap().remove("summaryMarkdown");
    early.as_object_mut().unwrap().remove("actionItemsJSON");
    let mut shown = put(&s, &early).await;
    assert!(outcomes(&s).is_empty());
    shown["summaryMarkdown"] = whole["summaryMarkdown"].clone();
    let shown = put(&s, &with(shown, &items())).await;
    assert_eq!(outcomes(&s), ["notes"]);
    assert_eq!(ledger_rows(&s).len(), 2);
    let mut renamed = shown;
    renamed["title"] = json!("월요일 회의");
    put(&s, &renamed).await;
    assert_eq!(outcomes(&s), ["notes"]);
}

#[tokio::test]
async fn a_phone_that_never_sends_notes_is_announced_as_a_transcript_after_the_wait() {
    let (s, _dir) = mac().await;
    let mut wire = recording(0, &[]);
    wire.as_object_mut().unwrap().remove("summaryMarkdown");
    let mut shown = put(&s, &wire).await;
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let mut m = s.get(id).unwrap();
    m.relay.as_mut().unwrap().announce_by = Some(now() - 1);
    s.save(&m).unwrap();
    // Also when the app was closed while it waited.
    let _router = router(s.chat.clone()).unwrap();
    assert!(s.get(id).unwrap().relay.unwrap().announce_by.is_none());
    announce(&s, &mut m);
    announce(&s, &mut m);
    assert_eq!(outcomes(&s), ["transcript"]);
    shown["summaryMarkdown"] = json!("- 늦게 온 요약");
    put(&s, &shown).await;
    assert_eq!(outcomes(&s), ["transcript"]);
}

#[tokio::test]
async fn an_old_library_is_not_announced_and_files_only_what_is_still_ahead() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let _ = set_settings(State(s.clone()), Json(json!({"ownerName":"박민성"})))
        .await
        .unwrap();
    // The phone never says which items are done, so last month's come only with a later date.
    let dated = |day: &str| {
        let mut list = items();
        list[0]["dueDay"] = json!(day);
        list[0]["dueText"] = json!(day);
        list
    };
    put(&s, &recording(40 * DAY, &dated("2020-01-02"))).await;
    assert!(ledger_rows(&s).is_empty());
    put(&s, &recording(40 * DAY, &dated("2099-01-02"))).await;
    assert_eq!(
        ledger_rows(&s),
        [row("견적서 보내기", "open", Some("2099-01-02"))]
    );
    // The first contact brings everything the phone already had, also from the last hour.
    for age in [2 * DAY, DAY / 24] {
        put(&s, &recording(age, &dated("2020-01-02"))).await;
    }
    assert!(outcomes(&s).is_empty());
    assert_eq!(ledger_rows(&s).len(), 5);
    // Later, another phone with its own old recordings joins. Friday's meeting is still news
    // on Monday, last month's is not.
    write(&s.dir.join("phone-library.json"), &(now() - 90 * DAY)).unwrap();
    put(&s, &recording(30 * DAY, &items())).await;
    assert!(outcomes(&s).is_empty());
    put(&s, &recording(3 * DAY, &items())).await;
    assert_eq!(outcomes(&s), ["notes"]);
}

#[tokio::test]
async fn an_item_in_the_ledger_is_followed_after_its_recording_has_become_old() {
    let (s, _dir) = mac().await;
    let shown = put(&s, &recording(0, &items())).await;
    let id = Uuid::parse_str(shown["uid"].as_str().unwrap()).unwrap();
    let mut m = s.get(id).unwrap();
    m.created_at -= 40 * 24 * 60 * 60 * 1000;
    s.save(&m).unwrap();
    // Named another way it is still the owner's, reworded it stays the same promise.
    let mut edited = items();
    edited[0]["assigneeName"] = json!("나");
    edited[2]["text"] = json!("큰 회의실 예약");
    let shown = put(&s, &with(shown, &edited)).await;
    assert_eq!(
        ledger_rows(&s),
        [
            row("견적서 보내기", "open", Some("2026-12-28")),
            row("큰 회의실 예약", "open", None),
        ]
    );
    edited.pop();
    put(&s, &with(shown, &edited)).await;
    assert_eq!(ledger_rows(&s)[1].1, "discarded");
}

#[tokio::test]
async fn a_rename_on_the_phone_leaves_a_mac_recording_waiting_for_its_notes() {
    let (s, _dir) = mac().await;
    let mut m = super::super::super::tests::fixture(&s);
    m.notes = None;
    m.wait_for_notes(NextStep::ConnectAi, NOTES_NEED_AI);
    s.save(&m).unwrap();
    let rows = request(&s, json!({"op":"list"})).await["rows"].clone();
    let mut wire = get(&s, &rows[0]).await;
    wire["title"] = json!("고객 미팅");
    let shown = put(&s, &wire).await;
    assert_eq!(shown["title"], "고객 미팅");
    let mut saved = s.get(m.id).unwrap();
    assert!(sync::locally_authored(&saved));
    assert!(saved.notes.is_none() && saved.phase == Phase::TranscriptReady);
    assert_eq!(saved.next_step, Some(NextStep::ConnectAi));
    assert_eq!(meeting_row(&saved)["title"], "고객 미팅");
    assert!(outcomes(&s).is_empty() && ledger_rows(&s).is_empty());
    // The notes this Mac writes later keep the name the person gave.
    s.set_model_call(|_| {
        Ok(
            json!({"title":"Generated","tldr":"- Done.","topics":[],"decisions":[],"promises":[]})
                .to_string(),
        )
    });
    saved.choice.timezone = "Asia/Seoul".into();
    s.save(&saved).unwrap();
    let request =
        json!({"expectedRevision":actions::revision(&saved).unwrap(),"expectedNoteModel":null});
    let request = Json(serde_json::from_value(request).unwrap());
    let _ = retry(State(s.clone()), Path(m.id), None, request)
        .await
        .unwrap();
    drop(s.worker.lock().await);
    let saved = s.get(m.id).unwrap();
    assert!(saved.phase == Phase::Complete);
    assert_eq!(saved.notes.unwrap().title, "고객 미팅");
}

#[tokio::test]
async fn what_synced_before_this_mac_knew_the_owner_is_filed_when_it_does() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let shown = put(&s, &recording(0, &items())).await;
    // The unnamed item needs review. 민성 could be anyone.
    assert_eq!(ledger_rows(&s), [row("회의실 예약", "open", None)]);
    let id = Uuid::parse_str(shown["uid"].as_str().unwrap()).unwrap();
    let settled = async || {
        // The filing task holds the worker once per recording.
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(2)).await;
            drop(s.worker.lock().await);
        }
    };
    let name = async |name: &str| {
        let name = Json(json!({"ownerName": name}));
        let _ = set_settings(State(s.clone()), name).await.unwrap();
        settled().await;
    };
    name("박민성").await;
    assert_eq!(ledger_rows(&s).len(), 2);
    // Another spelling of the profile gives nothing away.
    name("Minsung Park").await;
    assert!(ledger_rows(&s).iter().all(|r| r.1 == "open"));
    assert_eq!(ledger_rows(&s).len(), 2);

    // A recording an older version synced has no items filed until this one starts.
    let mut m = s.get(id).unwrap();
    m.relay.as_mut().unwrap().filed = None;
    s.save(&m).unwrap();
    filing::library(&s, false);
    settled().await;
    assert_eq!(s.get(id).unwrap().relay.unwrap().filed.unwrap().len(), 1);
    assert_eq!(ledger_rows(&s).len(), 2);
}

/// The cases of the phone's own `MeetingOwnerTests`, so both devices agree on whose it is.
#[test]
fn the_owner_is_recognized_the_way_the_phone_does_it() {
    let mine = |assignee: &str, owner: &str| {
        let owners: Vec<String> = Some(normalized(owner))
            .into_iter()
            .filter(|o| !o.is_empty())
            .collect();
        is_mine(Some(assignee), &owners)
    };
    assert!(is_mine(None, &["박민성".into()]));
    for (assignee, owner) in [
        ("  ", "박민성"),
        ("나", "박민성"),
        ("Me", ""),
        ("본인", "박민성"),
        ("김은씨", "김은씨"),
        ("박지님", "박지님"),
        ("김은씨 대표", "김은씨"),
        ("박지님 님", "박지님"),
        ("김은씨", "은씨"),
        ("박지님", "지님"),
        ("은씨님", "김은씨"),
        ("lee,  dana", "Lee, Dana"),
        (" 박민성 ", "박민성"),
        ("민성", "박민성"),
        ("박민성", "민성"),
        ("lee dana", "Dana Lee"),
        ("Dana", "Dana Lee"),
        ("Al", "Al Smith"),
        ("Lee Dana", "Dana"),
        ("민수", "남궁민수"),
        ("남궁민수", "민수"),
        ("민성님", "박민성"),
        ("민성 님", "박민성"),
        ("서연 팀장님", "이서연"),
        ("민성, 지현", "박민성"),
        ("도윤 / 민성", "박민성"),
        ("Dana & Tom", "Dana"),
    ] {
        assert!(mine(assignee, owner), "{assignee} is {owner}");
    }
    for (assignee, owner) in [
        ("myself", "Dana"),
        ("제가", "박민성"),
        ("민", "박민성"),
        ("박", "박민성"),
        ("이서", "이서연"),
        ("Lee", "Dana Lee"),
        ("박민성호", "박민성"),
        ("민성희", "박민성"),
        ("김민성", "박민성"),
        ("Minsung Kim", "Minsung Park"),
        ("Danae", "Dana"),
        ("Alan", "Al"),
        ("A", "Al Smith"),
        ("Smith", "Al Smith"),
        ("남궁", "남궁민수"),
        ("궁민수", "남궁민수"),
        ("남궁민", "궁민"),
        ("궁민", "남궁민"),
        ("Dana Lee Kim", "Dana"),
        (",", "박민성"),
        ("김대표", ""),
    ] {
        assert!(!mine(assignee, owner), "{assignee} is not {owner}");
    }
}

#[test]
fn a_lone_named_voice_stands_in_only_for_an_unknown_name() {
    let dir = tempdir().unwrap();
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    let line = |who: &str| json!({"channelRaw":"microphone","speakerKey":who,"text":"x"});
    let heard = |lines: Value, participants: Value| {
        owner_names(&s, &json!({"segments":lines,"participants":participants})).unwrap()
    };
    assert_eq!(
        heard(json!([line("민성"), line("민성")]), json!([])),
        ["민성"]
    );
    let nobody: [&str; 0] = [];
    assert_eq!(
        heard(json!([line("민성"), line("지현")]), json!([])),
        nobody
    );
    assert_eq!(heard(json!([line("Speaker 1")]), json!([])), nobody);
    assert_eq!(heard(json!([line("microphone:S1")]), json!([])), nobody);
    assert_eq!(
        heard(json!([line("김대표")]), json!([{"name":"김대표"}])),
        nobody
    );
    let known = Preferences {
        owner_name: Some("박민성".into()),
        ..Default::default()
    };
    write(&s.dir.join("preferences.json"), &known).unwrap();
    assert_eq!(heard(json!([line("김교수")]), json!([])), ["박민성"]);
}

#[tokio::test]
async fn phone_requires_a_named_short_solo_memo_and_no_other_action_or_participant() {
    for case in [
        "solo",
        "long",
        "other item",
        "joint",
        "another voice",
        "nobody",
        "unlabelled",
        "participant",
    ] {
        let (s, _dir) = mac().await;
        let mut list = vec![json!({"id":REPORT, "text":"Draft the plan","assigneeName":"Me"})];
        if case == "other item" {
            list.push(json!({"id":ROOM,"text":"Send it","assigneeName":"Casey"}));
        }
        if case == "joint" {
            list[0]["assigneeName"] = json!("Me & Casey");
        }
        if case == "nobody" {
            list[0]["assigneeName"] = Value::Null;
        }
        let mut wire = recording(0, &list);
        wire["duration"] = json!(if case == "long" { 601 } else { 600 });
        if case != "participant" {
            wire["participants"] = json!([]);
        }
        if case != "another voice" {
            wire["segments"][1]["speakerKey"] = wire["segments"][0]["speakerKey"].clone();
        }
        if case == "unlabelled" {
            wire["segments"][1]["speakerKey"] = Value::Null;
        }
        put(&s, &wire).await;
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1, "{case}");
        assert_eq!(
            rows[0].promisor_id == s.chat.memory.owner,
            case == "solo",
            "{case}"
        );
        let open = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
        assert_eq!(open.len(), usize::from(case != "solo"), "{case}");
    }
}

#[tokio::test]
async fn phone_answers_survive_resync_restart_and_yield_to_reassignment() {
    let (s, dir) = mac().await;
    let wire = put(&s, &recording(0, &items())).await;
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let view = detail(State(s.clone()), Path(id), None).await.unwrap().0;
    let questions = view["ownership"].as_array().unwrap();
    assert_eq!(questions.len(), 2);
    for (i, choice) in ["mine", "notTodo"].iter().enumerate() {
        let req = json!({"receiptIds":[questions[i]["id"]],"answer":choice});
        assert!(
            ownership::answer(
                State(s.clone()),
                Path(id),
                None,
                Json(serde_json::from_value(req).unwrap())
            )
            .await
            .unwrap()
            .0
        );
    }
    drop(s);
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    // The app lists its saved recordings when it starts.
    s.refresh_index(&s.get(id).unwrap()).unwrap();
    let mut edited = sent(&wire);
    edited[0]["text"] = json!("Draft the revised plan");
    let wire = put(&s, &with(wire, &edited)).await;
    let rows = s.brain().list_promises(None).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|p| p.promisor_id == s.chat.memory.owner && p.action == "Draft the revised plan")
    );
    assert_eq!(
        rows.iter()
            .filter(|p| p.status == PromiseStatus::Discarded)
            .count(),
        1
    );
    assert!(
        s.brain()
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .is_empty()
    );
    edited[0]["assigneeName"] = json!("Casey");
    put(&s, &with(wire, &edited)).await;
    assert!(
        s.brain()
            .list_promises(None)
            .unwrap()
            .iter()
            .all(|p| p.status == PromiseStatus::Discarded)
    );
}

#[tokio::test]
async fn m3_phone_namesake_does_not_become_an_owner_commitment() {
    let (s, _dir) = mac().await;
    let _ = set_settings(State(s.clone()), Json(json!({"ownerName":"Jordan Lee"})))
        .await
        .unwrap();
    let mut wire = recording(
        0,
        &[json!({"id":REPORT,"text":"Send draft","assigneeName":"Jordan Lee"})],
    );
    wire["participants"] = json!([{"name":"Jordan Lee","origin":"typed","email":"guest@example.test","emailOrigin":"typed"}]);
    put(&s, &wire).await;
    assert!(ledger_rows(&s).is_empty());
    assert!(
        s.brain()
            .list_people()
            .unwrap()
            .iter()
            .any(|p| p.display_name == "Jordan Lee" && p.id != s.chat.memory.owner)
    );
}

#[tokio::test]
async fn a_second_voice_reopens_only_automatic_phone_ownership() {
    let (s, _dir) = mac().await;
    let mut wire = recording(0, &items()[..1]);
    let second = wire["segments"][1].clone();
    wire["participants"] = json!([]);
    wire["segments"].as_array_mut().unwrap().pop();
    let mut wire = put(&s, &wire).await;
    assert_eq!(
        s.brain().list_promises(None).unwrap()[0].promisor_id,
        s.chat.memory.owner
    );
    wire["segments"].as_array_mut().unwrap().push(second);
    let wire = put(&s, &wire).await;
    let open = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    assert_eq!(open.len(), 1);
    assert_ne!(
        s.brain().list_promises(None).unwrap()[0].promisor_id,
        s.chat.memory.owner
    );
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let req =
        json!({"receiptIds":[format!("{}/{}", open[0].id, open[0].created_seq)],"answer":"mine"});
    let _ = ownership::answer(
        State(s.clone()),
        Path(id),
        None,
        Json(serde_json::from_value(req).unwrap()),
    )
    .await
    .unwrap();
    put(&s, &wire).await;
    assert!(
        s.brain()
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        s.brain().list_promises(None).unwrap()[0].promisor_id,
        s.chat.memory.owner
    );
}

#[tokio::test]
async fn phone_roster_precedes_reordered_and_given_owner_names() {
    for (owner, mention, present) in [
        ("Dana Shin", "Shin Dana", true),
        ("Dana Shin", "Dana", true),
        ("박서연", "서연", true),
        ("박서연", "서연님", true),
        ("박 서연", "서연 박", true),
        ("Dana Shin", "Shin Dana", false),
        ("박 서연", "서연 박", false),
    ] {
        let (s, _dir) = mac().await;
        let _ = set_settings(State(s.clone()), Json(json!({"ownerName":owner})))
            .await
            .unwrap();
        let mut wire = recording(
            0,
            &[json!({"id":REPORT,"text":"Send draft","assigneeName":mention})],
        );
        if present {
            wire["participants"] = json!([{"name":owner,"origin":"typed","email":"guest@other.test","emailOrigin":"typed"}]);
        }
        put(&s, &wire).await;
        assert_eq!(
            ledger_rows(&s).len(),
            usize::from(!present),
            "{owner}/{mention}"
        );
    }
}

#[tokio::test]
async fn phone_name_priority_table_checks_the_owner_ledger() {
    let typed = |name: &str| json!({"name":name,"origin":"typed"});
    let guest = |name: &str| json!({"name":name,"origin":"typed","email":"guest@other.test","emailOrigin":"typed"});
    for (roster, assignee, owner, mine) in [
        (vec![typed("민성")], "박민성", "박민성", true),
        (vec![typed("민성")], "민성", "박민성", true),
        (vec![typed("Dana")], "Dana Shin", "Dana Shin", true),
        (vec![typed("Dana")], "Dana", "Dana Shin", true),
        (vec![typed("Dana")], "Dana Lee", "Dana Shin", false),
        (vec![typed("민성")], "김민성", "박민성", false),
        (vec![guest("Dana Lee")], "Dana", "Dana Shin", false),
        (vec![guest("김민성")], "민성", "박민성", false),
        (vec![guest("민성")], "박민성", "박민성", true),
        (vec![guest("민성")], "민성", "박민성", false),
        (vec![guest("Dana Shin")], "Dana Shin", "Dana Shin", false),
        (vec![guest("Dana Shin")], "Shin Dana", "Dana Shin", false),
        (vec![guest("Dana Shin")], "Dana", "Dana Shin", false),
        (vec![], "José", "José García", true),
        (vec![], "Zoë", "Zoë Kim", true),
        (vec![], "Dana", "Lee, Dana", true),
        (vec![], "민성", "박민성", true),
        (vec![guest("박 민성")], "민성", "박민성", false),
        (vec![guest("Shin Dana")], "Dana", "Dana Shin", false),
        (vec![guest("Dana")], "Shin Dana CEO", "Dana Shin", true),
        (
            vec![typed("Dana"), guest("Dana Shin")],
            "Dana",
            "Dana Shin",
            false,
        ),
        (
            vec![typed("Dana Shin"), guest("Dana")],
            "Dana Shin",
            "Dana Shin",
            true,
        ),
        (
            vec![guest("Dana Lee"), typed("Dana Kim")],
            "Dana",
            "Dana Shin",
            false,
        ),
    ] {
        let (s, _dir) = mac().await;
        let _ = set_settings(State(s.clone()), Json(json!({"ownerName":owner})))
            .await
            .unwrap();
        let mut wire = recording(
            0,
            &[json!({"id":REPORT,"text":"Send draft","assigneeName":assignee})],
        );
        wire["participants"] = json!(roster);
        put(&s, &wire).await;
        assert_eq!(
            ledger_rows(&s).len(),
            usize::from(mine),
            "{roster:?} / {assignee} / {owner}"
        );
    }
}

#[tokio::test]
async fn phone_voice_name_files_an_unassigned_item_after_index_recovery() {
    let (s, dir) = mac().await;
    let mut wire = recording(
        0,
        &[json!({"id":REPORT,"text":"Send draft","assigneeName":"Unknown","evidence":[2.0]})],
    );
    wire["segments"][0]["speakerKey"] = json!("voice-one");
    let mut wire = put(&s, &wire).await;
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let receipt = s.brain().list_promises(None).unwrap().remove(0).id;
    drop(s);
    let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
    s.refresh_index(&s.get(id).unwrap()).unwrap();
    for name in ["Ari Finch", "Dana Reed", "Ari Finch"] {
        wire["segments"][0]["speakerName"] = json!(name);
        wire = put(&s, &wire).await;
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, receipt);
        assert_eq!(
            s.brain()
                .get_entity(&rows[0].promisor_id)
                .unwrap()
                .display_name,
            name
        );
        assert!(
            s.brain()
                .list_open_reviews(Some(ownership::KIND))
                .unwrap()
                .is_empty()
        );
    }
}

#[tokio::test]
async fn phone_channel_labels_and_conflicting_named_voice_stay_unassigned() {
    let (s, _dir) = mac().await;
    for (key, name, proposal) in [
        ("source:mic", "Me", "Unknown"),
        ("source:system", "Ari Finch", "Unknown"),
        ("voice-one", "Ari Finch", "본인"),
        ("voice-one", "Ari Finch", "박민성"),
        ("voice-one", "Other", "Unknown"),
    ] {
        let mut wire = recording(
            0,
            &[json!({
                "id":REPORT,"text":"Send draft","assigneeName":proposal,"evidence":[2.0]
            })],
        );
        wire["segments"][0]["speakerKey"] = json!(key);
        wire["segments"][0]["speakerName"] = json!(name);
        let wire = put(&s, &wire).await;
        put(&s, &wire).await;
    }
    assert_eq!(ledger_rows(&s).len(), 5);
}

#[tokio::test]
async fn phone_owner_proposal_does_not_name_the_unnamed_voice() {
    let (s, _dir) = mac().await;
    let mut wire = recording(
        0,
        &[json!({"id":REPORT,"text":"Send draft","assigneeName":"본인","evidence":[2.0]})],
    );
    wire["segments"][0]["speakerKey"] = json!("voice-one");
    let wire = put(&s, &wire).await;
    let id = Uuid::parse_str(wire["uid"].as_str().unwrap()).unwrap();
    let view = detail(State(s.clone()), Path(id), None).await.unwrap().0;
    let question = &view["ownership"][0];
    assert_eq!(question["voice"], false);
    assert_eq!(question["meFirst"], true);
    let request = json!({"receiptIds":question["receiptIds"],"answer":"mine"});
    let _ = ownership::answer(
        State(s.clone()),
        Path(id),
        None,
        Json(serde_json::from_value(request).unwrap()),
    )
    .await
    .unwrap();
    let m = s.get(id).unwrap();
    assert_eq!(speakers::ownership_turns(&s, &m).unwrap()[0].1, None);
}
