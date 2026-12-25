use super::tests::{fixture, service_with};
use super::*;
use arca_brain::{EntityKind, Promise as Entry, PromiseStatus};

fn app(dir: &FsPath) -> MeetingsApp {
    let s = service_with(dir, share::Share::new(Arc::new(share::Offline)));
    write(
        &s.dir.join("preferences.json"),
        &json!({"ownerName":"Mina"}),
    )
    .unwrap();
    s
}

/// Mina promised something on line 0 and the second voice on line 1. One microphone, 16 lines.
fn talk(s: &MeetingsApp, voices: &[usize]) -> Meeting {
    let mut m = fixture(s);
    m.phase = Phase::Complete;
    m.segments = (0..16)
        .map(|i| Segment {
            start_ms: i * 1000,
            end_ms: i * 1000 + 900,
            channel: None,
            text: format!("I will take care of part number {i}."),
        })
        .collect();
    let item = |who: &str, what: &str, segment| Promise {
        who: who.into(),
        what: what.into(),
        beneficiary: None,
        due: None,
        due_segment: None,
        segment,
        receipt: None,
        action_id: None,
    };
    m.notes.as_mut().unwrap().promises = vec![
        item("Mina", "Send the report", 0),
        item("Speaker 2", "Book the room", 1),
    ];
    if !voices.is_empty() {
        let lines: Vec<_> = (0..16).map(|i| voices[i % voices.len()]).collect();
        speakers::set_voices(s, &m, &lines);
    }
    notes::persist(s, &mut m).unwrap();
    s.save(&m).unwrap();
    m
}

fn name(s: &MeetingsApp, m: &Meeting, voice: usize, name: &str) {
    let revision = json!(speakers::detail(s, m).unwrap())["revision"].clone();
    let revision = revision.as_str().unwrap();
    speakers::name_voice(s, m.id, revision, format!("voice-{voice}"), Some(name)).unwrap();
}

fn who(s: &Meetings, id: &str) -> String {
    let entity = s.brain().get_entity(id).unwrap();
    if entity.id == s.chat.memory.owner {
        "me".into()
    } else if entity.kind == EntityKind::Person {
        entity.display_name
    } else {
        "nobody".into()
    }
}

fn entry(s: &Meetings, action: &str) -> Entry {
    let mut rows = s.brain().list_promises(None).unwrap();
    rows.retain(|p| p.action == action && p.status == PromiseStatus::Open);
    assert_eq!(rows.len(), 1, "{action}");
    rows.remove(0)
}

fn sides(s: &Meetings, action: &str) -> (String, String) {
    let p = entry(s, action);
    (who(s, &p.promisor_id), who(s, &p.beneficiary_id))
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

fn asks(s: &Meetings, action: &str) -> bool {
    let id = entry(s, action).id;
    let open = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    open.iter().any(|r| r.target_id == id)
}

async fn mine(s: &MeetingsApp, m: &Meeting, action: &str) {
    let id = format!("review/promise_owner/{}", entry(s, action).id);
    let input = json!({"receiptIds":[id],"answer":"mine"});
    let input = Json(serde_json::from_value(input).unwrap());
    let _ = ownership::answer(State(s.clone()), Path(m.id), None, input)
        .await
        .unwrap();
}

async fn choose(s: &MeetingsApp, m: &Meeting, action: &str, mut to: Value) -> Result<Json<bool>> {
    let p = entry(s, action);
    to["receipt"] = json!(p.id);
    if to["editId"].is_null() {
        to["editId"] = json!(Uuid::new_v4());
        to["expected"] = json!(ownership::person_page(s, &p.beneficiary_id).map(|p| p.id));
    }
    let input = Json(serde_json::from_value(to).unwrap());
    counterparts::choose(State(s.clone()), Path(m.id), None, input).await
}

#[tokio::test]
async fn naming_both_voices_of_a_talk_between_two_fills_in_every_side() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 1);
    assert_eq!(sides(&s, "Send the report"), pair("nobody", "nobody"));

    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "me"));
    assert_eq!(sides(&s, "Send the report"), pair("nobody", "nobody"));
    assert!(asks(&s, "Send the report"));

    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Send the report"), pair("me", "Noah"));
    assert!(!asks(&s, "Send the report"));

    // Saving again, and settling again, writes nothing.
    let mut m = s.get(m.id).unwrap();
    assert!(m.notes.as_ref().unwrap().promises[1].receipt.is_some());
    let seq = s.brain().current_seq().unwrap();
    assert!(!counterparts::settle(&s, &mut m).unwrap());
    notes::persist(&s, &mut m).unwrap();
    assert_eq!(s.brain().current_seq().unwrap(), seq);
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 2);

    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let shown = &view["meeting"]["notes"]["promises"];
    assert_eq!(shown[0]["to"]["name"], "Noah");
    assert_eq!(shown[1]["to"]["me"], true);
    assert_eq!(shown[1]["who"], "Noah");
}

#[tokio::test]
async fn saying_whose_it_is_also_fills_in_who_it_is_owed_to() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    name(&s, &m, 2, "Noah");
    mine(&s, &m, "Send the report").await;
    assert_eq!(sides(&s, "Send the report"), pair("me", "Noah"));
}

#[tokio::test]
async fn nobody_is_filled_in_without_proof_that_only_two_were_there() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    // A third voice.
    let m = talk(&s, &[1, 2, 3]);
    name(&s, &m, 2, "Noah");
    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "nobody"));

    // Voices that were never told apart.
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[]);
    m.participants = serde_json::from_value(
        json!([{"name":"Noah","email":null,"source":"transcript","personId":null}]),
    )
    .unwrap();
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    mine(&s, &m, "Send the report").await;
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));

    // Two voices in the call, and a microphone nobody told apart.
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.segments.push(Segment {
        start_ms: 20_000,
        end_ms: 21_000,
        channel: Some("microphone".into()),
        text: "And I am here too.".into(),
    });
    s.save(&m).unwrap();
    name(&s, &m, 2, "Noah");
    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));

    // One person's voice, split in two.
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    name(&s, &m, 2, "Noah");
    name(&s, &m, 1, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "nobody"));

    // A guest who may have been the second voice, or was missing.
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.participants = serde_json::from_value(
        json!([{"name":"Jisu","email":"jisu@example.com","source":"calendar","personId":null}]),
    )
    .unwrap();
    s.save(&m).unwrap();
    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "nobody"));
}

#[tokio::test]
async fn an_invited_person_who_spoke_is_the_one_it_is_owed_to() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.participants = serde_json::from_value(
        json!([{"name":"이서연","email":"noah@example.com","source":"calendar","personId":null}]),
    )
    .unwrap();
    s.save(&m).unwrap();
    name(&s, &m, 2, "서연");
    // Under the name of the invitation, whose page has the address.
    assert_eq!(sides(&s, "Book the room"), pair("이서연", "me"));
}

#[tokio::test]
async fn a_voice_given_another_name_moves_its_promise_and_leaves_none_behind() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    name(&s, &m, 2, "Noah");
    mine(&s, &m, "Send the report").await;
    name(&s, &m, 2, "Jisu");
    assert_eq!(sides(&s, "Book the room"), pair("Jisu", "me"));
    assert_eq!(sides(&s, "Send the report"), pair("me", "Jisu"));
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 2);

    // Taking the name back empties what it filled in, and keeps what the person answered.
    name(&s, &m, 2, "");
    assert_eq!(sides(&s, "Book the room"), pair("nobody", "nobody"));
    assert!(asks(&s, "Book the room"));
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
    assert!(!asks(&s, "Send the report"));

    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "me"));
    assert!(!asks(&s, "Book the room"));
}

#[tokio::test]
async fn an_answer_about_whose_it_is_outranks_the_voice() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    mine(&s, &m, "Send the report").await;
    name(&s, &m, 1, "Noah");
    assert_eq!(sides(&s, "Send the report").0, "me");
    name(&s, &m, 1, "");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
}

#[tokio::test]
async fn a_side_that_was_said_or_chosen_stays() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    let notes = m.notes.as_mut().unwrap();
    notes.promises.push(Promise {
        who: "Mina".into(),
        what: "Call the bank".into(),
        beneficiary: Some("Alex".into()),
        due: None,
        due_segment: None,
        segment: 2,
        receipt: None,
        action_id: None,
    });
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    name(&s, &m, 2, "Noah");
    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Call the bank"), pair("me", "Alex"));

    let named = json!({"to":"named","personName":"Sora"});
    let _ = choose(&s, &m, "Send the report", named).await.unwrap();
    let _ = choose(&s, &m, "Book the room", json!({"to":"nobody"}))
        .await
        .unwrap();
    name(&s, &m, 2, "Jisu");
    assert_eq!(sides(&s, "Send the report"), pair("me", "Sora"));
    assert_eq!(sides(&s, "Book the room"), pair("Jisu", "nobody"));

    // Nobody owes something to themselves, and a phone cannot choose here.
    assert!(
        choose(&s, &m, "Send the report", json!({"to":"me"}))
            .await
            .is_err()
    );
    let input = json!({"receipt":entry(&s, "Send the report").id,"to":"nobody","editId":"a","expected":null});
    let input = Json(serde_json::from_value(input).unwrap());
    let phone = Some(axum::Extension(super::super::idle::FromPhone));
    let refused = counterparts::choose(State(s.clone()), Path(m.id), phone, input).await;
    assert!(refused.is_err());
    assert_eq!(sides(&s, "Send the report"), pair("me", "Sora"));
}

#[tokio::test]
async fn one_voice_is_asked_about_until_somebody_is_known_or_the_person_does_not_know() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2, 2]);
    m.participants = serde_json::from_value(
        json!([{"name":"Noah","email":"noah@example.com","source":"calendar","personId":null}]),
    )
    .unwrap();
    s.save(&m).unwrap();
    let asked = counterparts::question(&s, &m);
    assert_eq!(asked["speakerId"], "voice-2");
    assert_eq!(asked["segment"], 1);
    assert_eq!(asked["quote"], m.segments[1].text);
    assert_eq!(asked["candidates"], json!(["Noah"]));
    let send = async |mut input: Value| {
        input["revision"] = json!(speakers::detail(&s, &m).unwrap())["revision"].clone();
        let input = Json(serde_json::from_value(input).unwrap());
        counterparts::answer_voice(State(s.clone()), Path(m.id), None, input).await
    };
    // The owner's own voice says nothing about who else was there.
    let me = json!({"answer":"me","speakerId":"voice-2"});
    let _ = send(me).await.unwrap();
    assert_eq!(sides(&s, "Book the room"), pair("me", "nobody"));
    assert_eq!(counterparts::question(&s, &m)["speakerId"], "voice-1");
    let named = json!({"answer":"named","speakerId":"voice-1","name":"Noah"});
    let _ = send(named).await.unwrap();
    assert_eq!(sides(&s, "Book the room"), pair("me", "Noah"));
    assert_eq!(counterparts::question(&s, &m), Value::Null);

    let m = talk(&s, &[1, 2]);
    assert!(counterparts::question(&s, &m).is_object());
    let unknown = |id: Value| {
        let input = json!({"answer":"unknown","revision":"","speakerId":id});
        Json(serde_json::from_value(input).unwrap())
    };
    // An answer to an earlier question leaves this one open.
    let late = unknown(json!("voice-1"));
    let late = counterparts::answer_voice(State(s.clone()), Path(m.id), None, late).await;
    assert!(late.is_err());
    let input = unknown(counterparts::question(&s, &m)["speakerId"].clone());
    let _ = counterparts::answer_voice(State(s.clone()), Path(m.id), None, input)
        .await
        .unwrap();
    assert_eq!(counterparts::question(&s, &m), Value::Null);
}

fn roster(rows: Value) -> Option<Vec<Participant>> {
    serde_json::from_value(rows).unwrap()
}

fn guest(name: &str, email: &str) -> Value {
    json!({"name":name,"email":email,"source":"calendar","personId":null})
}

#[tokio::test]
async fn a_receiver_that_was_said_survives_filing_and_every_change_of_the_voice() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.notes.as_mut().unwrap().promises[1].beneficiary = Some("Alex".into());
    s.save(&m).unwrap();
    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "Alex"));
    // Nobody owes something to themselves, and what was said is not forgotten over it.
    name(&s, &m, 2, "Alex");
    assert_eq!(sides(&s, "Book the room"), pair("Alex", "nobody"));
    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "Alex"));

    let sora = json!({"to":"named","personName":"Sora"});
    let _ = choose(&s, &m, "Book the room", sora).await.unwrap();
    name(&s, &m, 2, "Sora");
    assert_eq!(sides(&s, "Book the room"), pair("Sora", "nobody"));
    name(&s, &m, 2, "Noah");
    assert_eq!(sides(&s, "Book the room"), pair("Noah", "Sora"));
}

#[tokio::test]
async fn an_old_choice_sent_again_or_made_from_an_old_page_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    let first = json!({"to":"named","personName":"Sora","editId":"first","expected":null});
    let _ = choose(&s, &m, "Send the report", first.clone())
        .await
        .unwrap();
    let alex = json!({"to":"named","personName":"Alex"});
    let _ = choose(&s, &m, "Send the report", alex).await.unwrap();
    let _ = choose(&s, &m, "Send the report", first).await.unwrap();
    assert_eq!(sides(&s, "Send the report").1, "Alex");
    let stale = json!({"to":"nobody","editId":"stale","expected":null});
    assert!(choose(&s, &m, "Send the report", stale).await.is_err());
    let late = json!({"to":"named","personName":"Nobody Yet","editId":"late","expected":null});
    assert!(choose(&s, &m, "Send the report", late).await.is_err());
    let people = s.brain().list_people().unwrap();
    assert!(people.iter().all(|p| p.display_name != "Nobody Yet"));
    assert_eq!(sides(&s, "Send the report").1, "Alex");
}

#[tokio::test]
async fn an_interrupted_save_is_finished_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let before = talk(&s, &[1, 2]);
    name(&s, &before, 2, "Noah");
    // The ledger was written and the meeting was not.
    let after = s.get(before.id).unwrap();
    s.save(&before).unwrap();
    let mut m = s.get(before.id).unwrap();
    assert!(counterparts::settle(&s, &mut m).unwrap());
    let receipt = |m: &Meeting| m.notes.as_ref().unwrap().promises[1].receipt.clone();
    assert_eq!(receipt(&m), receipt(&after));
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 2);
    // Filed, and stopped before anybody said whose it was.
    let mut m = talk(&s, &[1, 2]);
    let key = format!("{}/promise/1", m.id);
    let items = sync::items(&m);
    notes::file_unclear(&s, &mut m, 1, &key, &items[1]).unwrap();
    let ask = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    assert_eq!(ask.iter().filter(|r| r.reason.contains("voice")).count(), 1);
}

#[tokio::test]
async fn merging_a_person_in_memory_does_not_make_them_a_stranger() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    name(&s, &m, 2, "Noah");
    let noah = entry(&s, "Book the room");
    let brain = s.brain();
    let full = notes::person(brain, &mut vec![], "Noah Kim").unwrap();
    let commit = notes::commit("merge", "merge");
    brain
        .merge_entities(&commit, &noah.promisor_id, &full, &noah.source_event_id)
        .unwrap();
    assert_eq!(sides(&s, "Book the room"), pair("Noah Kim", "me"));
    counterparts::settle(&s, &mut s.get(m.id).unwrap()).unwrap();
    assert_eq!(sides(&s, "Book the room"), pair("Noah Kim", "me"));
    name(&s, &m, 2, "");
    assert_eq!(sides(&s, "Book the room"), pair("nobody", "nobody"));
}

#[tokio::test]
async fn people_with_one_name_are_never_guessed_between() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.participants = roster(json!([
        guest("Alex", "a@example.com"),
        guest("Alex", "b@example.com")
    ]));
    s.save(&m).unwrap();
    assert_eq!(
        counterparts::question(&s, &m)["candidates"],
        json!(["Alex"])
    );
    name(&s, &m, 2, "Alex");
    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
    let left: Vec<_> = s.brain().list_promises(None).unwrap();
    assert_eq!(left.len(), 1, "which Alex promised it is not known");
}

#[tokio::test]
async fn a_name_on_one_line_does_not_make_its_voice_disappear() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[]);
    let mut lines = [1, 2].repeat(8);
    lines[15] = 3;
    speakers::set_voices(&s, &m, &lines);
    let revision = json!(speakers::detail(&s, &m).unwrap())["revision"].clone();
    let edit =
        json!({"revision":revision,"segment":15,"speakerId":"voice-3","choice":{"name":"Noah"}});
    let edit = Json(serde_json::from_value(edit).unwrap());
    let _ = speakers::correct_turn(State(s.clone()), Path(m.id), None, edit)
        .await
        .unwrap();
    name(&s, &m, 1, "Mina");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
    // That name is only shown here. It makes nobody, and nobody was met under it.
    let people = s.brain().list_people().unwrap();
    assert!(people.iter().all(|p| p.display_name != "Noah"));
    m = s.get(m.id).unwrap();
    let file = s.folder(m.id).join(SPEAKERS_FILE);
    assert!(confirmed_names(&json!(m), &file).is_empty());
}

#[tokio::test]
async fn a_line_that_is_not_its_voices_leaves_its_promise_unclear() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    name(&s, &m, 2, "Noah");
    let revision = json!(speakers::detail(&s, &m).unwrap())["revision"].clone();
    let edit =
        json!({"revision":revision,"segment":1,"speakerId":"voice-2","choice":{"name":"Dora"}});
    let edit = Json(serde_json::from_value(edit).unwrap());
    let _ = speakers::correct_turn(State(s.clone()), Path(m.id), None, edit)
        .await
        .unwrap();
    assert_eq!(sides(&s, "Book the room"), pair("nobody", "nobody"));
    assert!(asks(&s, "Book the room"));
    // Also when that line was the owner's own.
    for own in ["Mina", "Me", "나"] {
        let view = json!(speakers::display(&s, &m, true).unwrap());
        let edit = json!({"revision":view["revision"],"segment":1,
        "speakerId":view["turns"][1]["id"],"choice":{"name":own}});
        let edit = Json(serde_json::from_value(edit).unwrap());
        let _ = speakers::correct_turn(State(s.clone()), Path(m.id), None, edit)
            .await
            .unwrap();
        assert_eq!(sides(&s, "Book the room").0, "nobody", "{own}");
    }
}

#[tokio::test]
async fn a_promise_the_call_made_the_owners_is_doubted_with_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let line = |i: i64, channel: &str, text: String| Segment {
        start_ms: i * 10_000,
        end_ms: i * 10_000 + 900,
        channel: Some(channel.into()),
        text,
    };
    m.segments = vec![line(
        0,
        "microphone",
        "I will send the report tomorrow.".into(),
    )];
    let other = |i| {
        line(
            i,
            "system",
            format!("The other side talks about topic number {i}."),
        )
    };
    m.segments.extend((1..=20).map(other));
    let p = &mut m.notes.as_mut().unwrap().promises[0];
    p.beneficiary = None;
    let voices: Vec<_> = (0..21).map(|i| if i == 0 { 1 } else { 2 }).collect();
    speakers::set_voices(&s, &m, &voices);
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    assert_eq!(sides(&s, "Send report"), pair("me", "nobody"));
    assert!(!asks(&s, "Send report"));
    let revision = json!(speakers::detail(&s, &m).unwrap())["revision"].clone();
    let edit =
        json!({"revision":revision,"segment":0,"speakerId":"voice-1","choice":{"name":"Dora"}});
    let edit = Json(serde_json::from_value(edit).unwrap());
    let _ = speakers::correct_turn(State(s.clone()), Path(m.id), None, edit)
        .await
        .unwrap();
    assert_eq!(sides(&s, "Send report"), pair("nobody", "nobody"));
    assert!(asks(&s, "Send report"));

    // Nobody told the voices apart, and the owner says the microphone is theirs.
    m.id = Uuid::new_v4();
    fs::create_dir(s.folder(m.id)).unwrap();
    let p = &mut m.notes.as_mut().unwrap().promises[0];
    (p.what, p.receipt) = ("Send the slides".into(), None);
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = json!(speakers::detail(&s, &m).unwrap());
    let voice = view["turns"][0]["id"].as_str().unwrap().to_owned();
    let revision = view["revision"].as_str().unwrap();
    speakers::name_voice(&s, m.id, revision, voice, Some("Mina")).unwrap();
    assert_eq!(sides(&s, "Send the slides"), pair("me", "nobody"));
    assert!(!asks(&s, "Send the slides"));
}

#[tokio::test]
async fn a_name_on_lines_nobody_told_apart_decides_nothing() {
    let named = |s: &MeetingsApp, id: Uuid, line: usize, name: &str| {
        let m = s.get(id).unwrap();
        let view = json!(speakers::detail(s, &m).unwrap());
        let voice = view["turns"][line]["id"].as_str().unwrap().to_owned();
        let revision = view["revision"].as_str().unwrap();
        speakers::name_voice(s, id, revision, voice, Some(name)).unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[]);
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 1);
    named(&s, m.id, 0, "Hana");
    assert_eq!(sides(&s, "Send the report"), pair("nobody", "nobody"));
    assert!(asks(&s, "Send the report"));
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 1);

    // Two voices and a line that belongs to neither: Hana may be a third person.
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    let last = Segment {
        start_ms: 30_000,
        end_ms: 30_900,
        ..m.segments[0].clone()
    };
    m.segments.push(last);
    s.save(&m).unwrap();
    named(&s, m.id, 0, "Mina");
    named(&s, m.id, 16, "Hana");
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));

    // The owner spoke in that line, so one of the two voices may be a third person.
    for own in ["Mina", "Me", "나"] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        let mut m = talk(&s, &[1, 2]);
        m.segments.push(Segment {
            start_ms: 30_000,
            end_ms: 30_900,
            ..m.segments[0].clone()
        });
        s.save(&m).unwrap();
        mine(&s, &m, "Send the report").await;
        named(&s, m.id, 16, "Dora");
        named(&s, m.id, 1, "Alex");
        named(&s, m.id, 16, own);
        assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"), "{own}");
    }
}

#[tokio::test]
async fn the_owners_own_voice_stays_theirs_after_the_account_is_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    let revision = json!(speakers::detail(&s, &m).unwrap())["revision"].clone();
    let me = json!({"answer":"me","speakerId":"voice-2","revision":revision});
    let me = Json(serde_json::from_value(me).unwrap());
    let _ = counterparts::answer_voice(State(s.clone()), Path(m.id), None, me)
        .await
        .unwrap();
    assert_eq!(sides(&s, "Book the room").0, "me");
    write(
        &s.dir.join("preferences.json"),
        &json!({"ownerName":"Dana"}),
    )
    .unwrap();
    let mut m = s.get(m.id).unwrap();
    counterparts::settle(&s, &mut m).unwrap();
    assert_eq!(sides(&s, "Book the room").0, "me");
    let file = s.folder(m.id).join(SPEAKERS_FILE);
    assert!(confirmed_names(&json!(m), &file).is_empty());
}

#[tokio::test]
async fn replacing_a_participant_replaces_who_it_is_owed_to() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    let mut alex = guest("Alex", "alex@example.com");
    alex["heard"] = json!(true);
    m.participants = roster(json!([alex]));
    notes::link_participants(&s, &mut m).unwrap();
    counterparts::settle(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    mine(&s, &m, "Send the report").await;
    assert_eq!(sides(&s, "Send the report"), pair("me", "Alex"));
    let edit = json!({"revision":actions::revision(&s.get(m.id).unwrap()).unwrap(),
        "from":{"name":"Alex","email":"alex@example.com"},"to":{"name":"Sora","email":"sora@example.com"}});
    let edit = Json(serde_json::from_value(edit).unwrap());
    let _ = participants::edit(State(s.clone()), Path(m.id), edit)
        .await
        .unwrap();
    assert_eq!(sides(&s, "Send the report"), pair("me", "Sora"));
    // Without an address too, and the row no longer leads to the page of somebody else.
    let edit = json!({"revision":actions::revision(&s.get(m.id).unwrap()).unwrap(),
        "from":{"name":"Sora","email":"sora@example.com"},"to":{"name":"Hana"}});
    let edit = Json(serde_json::from_value(edit).unwrap());
    let rows = participants::edit(State(s.clone()), Path(m.id), edit)
        .await
        .unwrap()
        .0;
    assert_eq!(sides(&s, "Send the report"), pair("me", "Hana"));
    assert!(rows[0].person_id.is_none());
}

#[tokio::test]
async fn a_new_summary_that_hears_a_third_person_takes_the_guess_back() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = talk(&s, &[1, 2]);
    m.segments[4].text = "Dora, can you hear us now?".into();
    speakers::set_voices(&s, &m, &[1, 2].repeat(8));
    let mut noah = guest("Noah", "noah@example.com");
    noah["heard"] = json!(true);
    m.participants = roster(json!([noah]));
    notes::link_participants(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    mine(&s, &m, "Send the report").await;
    assert_eq!(sides(&s, "Send the report"), pair("me", "Noah"));
    s.set_model_call(|_| {
        let heard = json!([{"name":"Dora","segment":4}]);
        Ok(json!({"summary":[],"decisions":[],"participants":heard}).to_string())
    });
    let m = s.get(m.id).unwrap();
    let input = json!({"expectedRevision":actions::revision(&m).unwrap(),"expectedNoteModel":null});
    let input = Json(serde_json::from_value(input).unwrap());
    let _ = actions::resummarize(State(s.clone()), Path(m.id), None, input)
        .await
        .unwrap();
    assert_eq!(sides(&s, "Send the report"), pair("me", "nobody"));
}

#[test]
fn an_item_keeps_its_id_for_the_phone_when_its_receipt_comes_late() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = talk(&s, &[1, 2]);
    let id = |m: &Meeting| sync::actions_wire::native_id(m, 1).unwrap();
    let before = id(&m);
    name(&s, &m, 2, "Noah");
    let after = s.get(m.id).unwrap();
    assert!(after.notes.as_ref().unwrap().promises[1].receipt.is_some());
    assert_eq!(id(&after), before);
}

#[test]
fn an_invitation_alone_is_not_attendance() {
    let row = |name: &str, more: Value| {
        let mut row = guest(name, "");
        let more = more.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(more);
        row
    };
    let meeting = json!({"participants":[
        row("Absent", json!({})), row("Corrected", json!({"confirmed":true})),
        row("Heard", json!({"heard":true})), row("Spoke", json!({"source":"transcript"})),
    ]});
    assert_eq!(attended(&meeting, vec![]).0, [false, true, true, true]);
    // The voice was called by a part of the name on the invitation.
    let spoke = || vec!["Alex".to_owned(), "Sora".to_owned()];
    let meeting = json!({"participants":[guest("Alex Kim", ""), guest("Dora", "")]});
    let (there, rest) = attended(&meeting, spoke());
    assert_eq!((there, rest), (vec![true, false], vec!["Sora".to_owned()]));
    let meeting = json!({"participants":[guest("Alex Kim", ""), guest("Alex Cho", "")]});
    assert_eq!(attended(&meeting, spoke()).0, [false, false]);
}
