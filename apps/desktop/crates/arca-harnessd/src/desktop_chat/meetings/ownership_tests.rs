use super::tests::{fixture, service_with};
use super::*;
use arca_brain::{PromiseState, PromiseStatus};

fn app(dir: &FsPath) -> MeetingsApp {
    service_with(dir, share::Share::new(Arc::new(share::Offline)))
}

fn owner(s: &Meetings) {
    write(
        &s.dir.join("preferences.json"),
        &json!({"ownerName":"Mina"}),
    )
    .unwrap();
}

fn save(s: &MeetingsApp) -> Meeting {
    let mut m = fixture(s);
    m.phase = Phase::Complete;
    notes::persist(s, &mut m).unwrap();
    s.save(&m).unwrap();
    m
}

#[tokio::test]
async fn no_channels_named_owner_requires_review_and_answer_survives_new_summary_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let m = save(&s);
    let id = m.id;
    // Keep automatic diagrams from racing the scripted summary call.
    let action = s.recording_action.lock().await;
    let view = detail(State(s.clone()), Path(id), None).await.unwrap().0;
    drop(action);
    assert_eq!(view["ownership"].as_array().unwrap().len(), 1);
    assert!(view["ownership"][0]["reason"].is_string());
    assert_eq!(
        view["meeting"]["notes"]["promises"][0]["unclearWhose"],
        true
    );
    assert!(
        s.brain()
            .list_people()
            .unwrap()
            .iter()
            .all(|p| p.display_name != "Mina")
    );
    assert!(ownership::candidate("Mina", &ownership::names(&s)));
    let req =
        json!({"receiptIds":[view["ownership"][0]["id"]],"answer":"named","personName":"Casey"});
    let answer = || Json(serde_json::from_value(req.clone()).unwrap());
    assert!(
        ownership::answer(State(s.clone()), Path(id), None, answer())
            .await
            .unwrap()
            .0
    );
    let seq = s.brain().current_seq().unwrap();
    assert!(
        ownership::answer(State(s.clone()), Path(id), None, answer())
            .await
            .unwrap()
            .0
    );
    assert_eq!(seq, s.brain().current_seq().unwrap());
    let tag = arca_hashline::tag(1, &m.notes.as_ref().unwrap().tldr);
    s.set_model_call(move |_| Ok(json!({"summary":[{"op":"replace","pos":tag,"lines":["Updated notes."]}],"decisions":[]}).to_string()));
    let input = json!({"expectedRevision":actions::revision(&m).unwrap(),"expectedNoteModel":null});
    assert!(
        actions::resummarize(
            State(s.clone()),
            Path(id),
            None,
            Json(serde_json::from_value(input).unwrap())
        )
        .await
        .unwrap()
        .0
    );
    drop(s);
    let s = app(dir.path());
    ownership::backfill(&s).unwrap();
    let view = detail(State(s.clone()), Path(id), None).await.unwrap().0;
    assert_eq!(view["meeting"]["notes"]["tldr"], "Updated notes.");
    assert_eq!(view["meeting"]["notes"]["promises"][0]["who"], "Casey");
    assert_eq!(view["ownership"], json!([]));
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 1);
}

#[tokio::test]
async fn unidentified_promises_are_saved_and_each_opens_a_review() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let notes = m.notes.as_mut().unwrap();
    notes.promises[0].who = "Unknown".into();
    let mut numbered = notes.promises[0].clone();
    numbered.who = "Speaker 2".into();
    notes.promises.push(numbered);
    notes::persist(&s, &mut m).unwrap();
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();

    let action = s.recording_action.lock().await;
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    drop(action);
    let promises = &view["meeting"]["notes"]["promises"];
    assert_eq!(promises[0]["unclearWhose"], true);
    assert!(promises[1]["receipt"].is_string());
    assert_eq!(view["ownership"].as_array().unwrap().len(), 2);
    assert_eq!(s.brain().list_promises(None).unwrap().len(), 2);
    let people = s.brain().list_people().unwrap();
    assert_eq!(
        people
            .iter()
            .filter(|p| p.id != s.chat.memory.owner)
            .map(|p| p.display_name.as_str())
            .collect::<Vec<_>>(),
        ["Alex"]
    );
}

#[tokio::test]
async fn route_rejects_foreign_closed_and_phone_answers_before_changing_anything() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let a = save(&s);
    let b = save(&s);
    let receipt = &a.notes.as_ref().unwrap().promises[0].receipt;
    let row = s
        .brain()
        .list_promises(None)
        .unwrap()
        .into_iter()
        .find(|p| Some(&p.id) == receipt.as_ref())
        .unwrap();
    let review = s
        .brain()
        .list_open_reviews(Some(ownership::KIND))
        .unwrap()
        .into_iter()
        .find(|r| r.target_id == row.id)
        .unwrap();
    let question = format!("{}/{}", review.id, review.created_seq);
    let answer =
        || Json(serde_json::from_value(json!({"receiptIds":[question],"answer":"mine"})).unwrap());
    assert!(
        ownership::answer(State(s.clone()), Path(b.id), None, answer())
            .await
            .is_err()
    );
    assert!(
        ownership::answer(
            State(s.clone()),
            Path(a.id),
            Some(Extension(super::super::idle::FromPhone)),
            answer()
        )
        .await
        .is_err()
    );
    for bad in ["not-an-entity", &row.beneficiary_id] {
        assert!(
            s.brain()
                .change_promisor(&notes::commit("bad", bad), &row.id, bad)
                .is_err()
        );
    }
    s.brain()
        .discard_promise(&notes::commit("drop", "one"), &row.id, row.seq)
        .unwrap();
    let before = s.brain().current_seq().unwrap();
    assert!(
        ownership::answer(State(s.clone()), Path(a.id), None, answer())
            .await
            .is_err()
    );
    assert!(
        s.brain()
            .change_promisor(
                &notes::commit("closed", "one"),
                &row.id,
                &s.chat.memory.owner
            )
            .is_err()
    );
    assert_eq!(before, s.brain().current_seq().unwrap());
}

#[test]
fn backfill_retries_bad_row_without_blocking_snoozed_then_runs_once() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let a = save(&s);
    let b = save(&s);
    let c = save(&s);
    let marker = s.dir.join("promise-ownership-v1.json");
    ownership::backfill(&s).unwrap();
    assert!(!marker.exists());
    for (m, close) in [(&b, false), (&c, true)] {
        let receipt = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .as_ref()
            .unwrap();
        let row = s
            .brain()
            .list_promises(None)
            .unwrap()
            .into_iter()
            .find(|p| &p.id == receipt)
            .unwrap();
        let command = notes::commit(receipt, "test");
        if close {
            s.brain()
                .discard_promise(&command, receipt, row.seq)
                .unwrap();
        } else {
            s.brain()
                .set_promise_state(
                    &command,
                    receipt,
                    row.seq,
                    PromiseState::Snoozed {
                        until: now() + 60000,
                    },
                )
                .unwrap();
        }
    }
    owner(&s);
    fs::write(s.folder(a.id).join("meeting.json"), b"broken").unwrap();
    ownership::backfill(&s).unwrap();
    assert!(!marker.exists());
    let open = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(
        Some(&open[0].target_id),
        b.notes.as_ref().unwrap().promises[0].receipt.as_ref()
    );
    s.save(&a).unwrap();
    ownership::backfill(&s).unwrap();
    assert!(marker.exists());
    let seq = s.brain().current_seq().unwrap();
    ownership::backfill(&s).unwrap();
    assert_eq!(s.brain().current_seq().unwrap(), seq);
    assert_eq!(
        s.brain()
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .len(),
        2
    );
    let closed = s
        .brain()
        .list_promises(None)
        .unwrap()
        .into_iter()
        .find(|p| p.status == PromiseStatus::Discarded)
        .unwrap();
    assert_eq!(
        s.brain()
            .get_entity(&closed.promisor_id)
            .unwrap()
            .display_name,
        "Mina"
    );
}

#[tokio::test]
async fn all_mine_is_atomic_and_updates_the_ledger_and_detail_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let items = &mut m.notes.as_mut().unwrap().promises;
    let mut second = items[0].clone();
    second.what = "Review the plan".into();
    items.push(second);
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let _action = s.recording_action.lock().await;
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let ids: Vec<_> = view["ownership"]
        .as_array()
        .unwrap()
        .iter()
        .map(|question| question["id"].clone())
        .collect();
    assert_eq!(ids.len(), 2);
    let req = json!({"receiptIds":ids,"answer":"mine"});
    for _ in 0..2 {
        assert!(
            ownership::answer(
                State(s.clone()),
                Path(m.id),
                None,
                Json(serde_json::from_value(req.clone()).unwrap())
            )
            .await
            .unwrap()
            .0
        );
    }
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    assert_eq!(view["ownership"], json!([]));
    assert!(
        view["meeting"]["notes"]["promises"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["ownerConfirmed"] == true)
    );
    let open = super::super::briefing::records::commitments(&s.chat.memory, &[], now()).unwrap();
    assert_eq!(open.len(), 2);
    assert!(open.iter().all(|p| p.mine == Some(true)));
}

/// Copying, printing, sharing and asking read `effective_notes`; the page reads `detail`.
#[tokio::test]
async fn copies_and_questions_carry_the_answer_and_never_the_guess() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let m = save(&s);
    let _action = s.recording_action.lock().await;
    let noted = |s: &MeetingsApp| {
        let notes = promises::effective_notes(s, &m).unwrap().unwrap();
        notes.promises[0].who.clone()
    };
    assert_eq!(noted(&s), "");
    assert_eq!(ownership::named(""), "unclear whose");
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let question = &view["ownership"][0];
    assert_eq!(question["quote"], "I will send the report.");
    assert_eq!(question["segment"], 0);
    let req = json!({"receiptIds":[question["id"]],"answer":"mine"});
    let answer = Json(serde_json::from_value(req).unwrap());
    let done = ownership::answer(State(s.clone()), Path(m.id), None, answer).await;
    assert!(done.unwrap().0);
    assert_eq!(noted(&s), "Mina");
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    assert_eq!(view["meeting"]["notes"]["promises"][0]["who"], "Mina");
    assert_eq!(
        view["meeting"]["notes"]["promises"][0]["ownerConfirmed"],
        true
    );
    // The saved note keeps what the model wrote.
    assert_eq!(s.get(m.id).unwrap().notes.unwrap().promises[0].who, "Mina");
}

#[tokio::test]
async fn the_one_it_was_owed_to_can_be_the_one_who_owes_it() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    // The note says Mina owes it to Alex. Alex said it.
    let m = save(&s);
    let row = s.brain().list_promises(None).unwrap().remove(0);
    let alex = row.beneficiary_id.clone();
    assert_eq!(s.brain().get_entity(&alex).unwrap().display_name, "Alex");
    let review = s
        .brain()
        .list_open_reviews(Some(ownership::KIND))
        .unwrap()
        .into_iter()
        .find(|r| r.target_id == row.id)
        .unwrap();
    let question = format!("{}/{}", review.id, review.created_seq);
    let req = json!({"receiptIds":[question],"answer":"person","personId":alex});
    for _ in 0..2 {
        let answer = Json(serde_json::from_value(req.clone()).unwrap());
        assert!(
            ownership::answer(State(s.clone()), Path(m.id), None, answer)
                .await
                .unwrap()
                .0
        );
    }
    let row = s.brain().list_promises(None).unwrap().remove(0);
    assert_eq!(row.promisor_id, alex);
    let to = s.brain().get_entity(&row.beneficiary_id).unwrap();
    assert_eq!(to.display_name, "Meeting participants");
}

/// The recording's first promise and who owes it.
fn owed_by(s: &MeetingsApp, m: &Meeting) -> (String, String) {
    let receipt = m.notes.as_ref().unwrap().promises[0].receipt.clone();
    let receipt = receipt.unwrap();
    let rows = s.brain().list_promises(None).unwrap();
    let row = rows.into_iter().find(|p| p.id == receipt).unwrap();
    (receipt, row.promisor_id)
}

#[test]
fn backfill_finishes_without_a_deleted_recording() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let gone = save(&s);
    let kept = save(&s);
    owner(&s);
    fs::remove_dir_all(s.folder(gone.id)).unwrap();
    ownership::backfill(&s).unwrap();
    assert!(s.dir.join("promise-ownership-v1.json").exists());
    let open = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].target_id, owed_by(&s, &kept).0);
}

#[test]
fn backfill_keeps_an_answer_that_names_somebody_with_the_owners_name() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let m = save(&s);
    let (receipt, namesake) = owed_by(&s, &m);
    ownership::ask(s.brain(), &receipt, "test").unwrap();
    s.brain()
        .answer_promise_reviews(
            &notes::commit("answer", "test"),
            std::slice::from_ref(&receipt),
            Some(&namesake),
            None,
        )
        .unwrap();
    owner(&s);
    // Enough distinct words on the other side to prove a call, so the rule alone would say "mine".
    let mut call = s.get(m.id).unwrap();
    call.segments[0].channel = Some("microphone".into());
    for i in 0..20 {
        let mut line = call.segments[0].clone();
        line.channel = Some("system".into());
        line.text = format!("The other side says sentence number {i}");
        (line.start_ms, line.end_ms) = (60_000 + i * 1_000, 60_900 + i * 1_000);
        call.segments.push(line);
    }
    s.save(&call).unwrap();
    ownership::backfill(&s).unwrap();
    assert_eq!(owed_by(&s, &m).1, namesake);
    assert!(s.dir.join("promise-ownership-v1.json").exists());
}

#[tokio::test]
async fn answering_a_voice_keeps_the_third_person_promise_open() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let labels = serde_json::from_value(json!([{"key":"voice-1","name":""}])).unwrap();
    let annotations = speakers::archive_annotations(&m, labels).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    let items = &mut m.notes.as_mut().unwrap().promises;
    items[0].who = "Speaker 1".into();
    let mut second = items[0].clone();
    second.what = "Send the agenda".into();
    items.push(second.clone());
    second.what = "Send the quote".into();
    second.proposed_owner = Some("Dana".into());
    items.push(second);
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();

    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let questions = view["ownership"].as_array().unwrap();
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0]["receiptIds"].as_array().unwrap().len(), 2);
    assert_eq!(questions[0]["quote"], "I will send the report.");
    assert_eq!(questions[1]["suggestedName"], "Dana");

    let request = json!({"receiptIds":questions[0]["receiptIds"],"answer":"mine"});
    let _ = ownership::answer(
        State(s.clone()),
        Path(m.id),
        None,
        Json(serde_json::from_value(request).unwrap()),
    )
    .await
    .unwrap();
    let mut m = s.get(m.id).unwrap();
    notes::persist(&s, &mut m).unwrap();
    assert_eq!(
        speakers::ownership_turns(&s, &m).unwrap()[0].1.as_deref(),
        Some("Me")
    );
    let rows = s.brain().list_promises(None).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .filter(|p| p.promisor_id == s.chat.memory.owner)
            .count(),
        2
    );
    assert_eq!(
        s.brain()
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn named_voice_keeps_the_same_receipt_when_renamed_removed_and_restored() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let annotations = speakers::archive_annotations(
        &m,
        serde_json::from_value(json!([{"key":"voice","name":""}])).unwrap(),
    )
    .unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    let id = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    speakers::name_voice(&s, m.id, &id, "Ari").unwrap();
    let note = &mut m.notes.as_mut().unwrap().promises[0];
    note.who = "화자 1".into();
    note.proposed_owner = Some("Unknown".into());
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let original = s.brain().list_promises(None).unwrap().remove(0);
    for (name, expected) in [("Dana", "Dana"), ("", "Unassigned"), ("Ari", "Ari")] {
        let before = serde_json::to_value(speakers::detail(&s, &m).unwrap()).unwrap();
        let edit = json!({"revision":before["revision"],"speakerId":id,"name":name});
        let _ = speakers::rename(
            State(s.clone()),
            Path(m.id),
            Json(serde_json::from_value(edit).unwrap()),
        )
        .await
        .unwrap();
        m = s.get(m.id).unwrap();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, original.id);
        assert_eq!(
            s.brain()
                .get_entity(&rows[0].promisor_id)
                .unwrap()
                .display_name,
            expected
        );
        assert_eq!(
            s.brain()
                .list_open_reviews(Some(ownership::KIND))
                .unwrap()
                .len(),
            usize::from(name.is_empty())
        );
    }
}

#[tokio::test]
async fn a_new_voice_partition_keeps_the_receipts_and_manual_owner() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let mut other = m.segments[0].clone();
    other.start_ms += 4000;
    other.end_ms += 4000;
    other.text = "I will send the agenda.".into();
    m.segments.push(other);
    let notes = m.notes.as_mut().unwrap();
    notes.promises[0].who = "Speaker 1".into();
    notes.promises[0].proposed_owner = Some("Unknown".into());
    let mut second = notes.promises[0].clone();
    second.segment = 1;
    second.what = "Send the agenda".into();
    notes.promises.push(second);

    let layout = |m: &Meeting, left, right| {
        let labels = serde_json::from_value(json!([
            {"key":left,"name":""},{"key":right,"name":""}
        ]))
        .unwrap();
        speakers::save(&s, m.id, &speakers::archive_annotations(m, labels).unwrap()).unwrap();
    };
    layout(&m, "joined", "joined");
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    assert_eq!(
        view["ownership"][0]["receiptIds"].as_array().unwrap().len(),
        2
    );
    let first = m.notes.as_ref().unwrap().promises[0]
        .receipt
        .clone()
        .unwrap();
    let second = m.notes.as_ref().unwrap().promises[1]
        .receipt
        .clone()
        .unwrap();

    layout(&m, "split-2", "split-1");
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    assert_eq!(view["ownership"].as_array().unwrap().len(), 2);
    let voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    speakers::name_voice(&s, m.id, &voice, "Ari Finch").unwrap();
    notes::persist(&s, &mut m).unwrap();
    let brain = s.brain();
    let manual = brain
        .create_entity(
            &notes::commit("manual", "Casey Reed"),
            arca_brain::EntityKind::Person,
            "Casey Reed",
        )
        .unwrap()
        .value
        .id;
    brain
        .change_promisor(&notes::commit("manual owner", &first), &first, &manual)
        .unwrap();

    layout(&m, "joined-again", "joined-again");
    let voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    speakers::name_voice(&s, m.id, &voice, "Dana Reed").unwrap();
    notes::persist(&s, &mut m).unwrap();
    notes::persist(&s, &mut m).unwrap();
    let rows = brain.list_promises(None).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter().find(|p| p.id == first).unwrap().promisor_id,
        manual
    );
    let from_voice = rows.iter().find(|p| p.id == second).unwrap();
    assert_eq!(
        brain
            .get_entity(&from_voice.promisor_id)
            .unwrap()
            .display_name,
        "Dana Reed"
    );
    assert!(
        brain
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn recovery_fills_recent_skipped_items_once_and_leaves_old_meetings_alone() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut ids = Vec::new();
    for days in [31, 10, 1] {
        let mut m = fixture(&s);
        m.created_at -= days * 24 * 60 * 60 * 1000;
        m.phase = Phase::Complete;
        m.notes.as_mut().unwrap().promises[0].who = "Speaker 2".into();
        if days == 10 {
            let event = notes::recording_event(&s, &m).unwrap();
            let brain = s.brain();
            let input = arca_brain::NewPromise {
                commitment_key: format!("{}/promise/0", m.id),
                promisor_id: ownership::unassigned(brain).unwrap(),
                beneficiary_id: s.chat.memory.owner.clone(),
                action: "Send report".into(),
                source_event_id: event.id,
                source_span: arca_brain::SourceSpan::Record,
                due: None,
            };
            let row = brain
                .add_promise(&notes::commit("old unassigned", "report"), input, None)
                .unwrap()
                .value;
            let item = &mut m.notes.as_mut().unwrap().promises[0];
            item.who = "Mina".into();
            item.receipt = Some(row.id);
        }
        s.save(&m).unwrap();
        ids.push(m.id);
    }
    let corrupt = fixture(&s);
    fs::write(s.folder(corrupt.id).join("meeting.json"), b"{").unwrap();
    ownership::recover_notes(&s).unwrap();
    assert!(s.dir.join("promise-note-recovery-v1.json").is_file());
    let before = s.brain().current_seq().unwrap();
    ownership::recover_notes(&s).unwrap();
    assert_eq!(s.brain().current_seq().unwrap(), before);
    let marker = s.dir.join("promise-note-recovery-v1.json");
    let read_marker = || super::read::<Value>(&marker).unwrap();
    assert_eq!(read_marker()["failed"], json!([corrupt.id]));
    assert_eq!(read_marker()["retries"], 1);
    for _ in 0..4 {
        ownership::recover_notes(&s).unwrap();
    }
    assert_eq!(read_marker()["retries"], 3);
    let reviews = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
    assert_eq!(reviews.len(), 2);
    let recent = s.get(ids[2]).unwrap();
    assert_eq!(
        recent.notes.unwrap().promises[0].receipt.as_deref(),
        Some(reviews[0].target_id.as_str())
    );
    assert!(
        s.get(ids[0]).unwrap().notes.unwrap().promises[0]
            .receipt
            .is_none()
    );
}

#[tokio::test]
async fn dominant_mic_is_only_a_suggestion_and_other_channels_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    m.segments.clear();
    let mut labels = Vec::new();
    for i in 0..25 {
        m.segments.push(Segment {
            start_ms: i * 2000,
            end_ms: i * 2000 + 1500,
            channel: Some(if i < 20 { "system" } else { "microphone" }.into()),
            text: if i < 20 {
                format!("The service monitor logged incident number {i}")
            } else {
                format!("I will deliver the revised artwork tomorrow, version {i}")
            },
        });
        labels.push(json!({"key": if i < 20 { "remote" } else if i < 24 { "majority" } else { "minority" }, "name":""}));
    }
    let annotations =
        speakers::archive_annotations(&m, serde_json::from_value(json!(labels)).unwrap()).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    let list = &mut m.notes.as_mut().unwrap().promises;
    let template = list.remove(0);
    for i in [0, 20, 24] {
        let mut note = template.clone();
        note.who = "Unknown".into();
        note.segment = i;
        note.what = format!("Follow up on project {i}");
        list.push(note);
    }
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let questions = view["ownership"].as_array().unwrap();
    assert_eq!(
        questions
            .iter()
            .map(|q| q["meFirst"].as_bool().unwrap())
            .collect::<Vec<_>>(),
        [false, true, false]
    );
    assert!(
        s.brain()
            .list_promises(None)
            .unwrap()
            .iter()
            .all(|p| p.promisor_id != s.chat.memory.owner)
    );
}

#[tokio::test]
async fn renamed_channels_remain_unassigned_on_save_and_recovery() {
    for recover in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.segments[0].channel = Some("mic".into());
        let mut system = m.segments[0].clone();
        system.channel = Some("system".into());
        system.start_ms += 5000;
        system.end_ms += 5000;
        m.segments.push(system);
        let items = &mut m.notes.as_mut().unwrap().promises;
        items[0].who = "Unknown".into();
        items[0].proposed_owner = Some("Unknown".into());
        let mut second = items[0].clone();
        second.segment = 1;
        second.what = "Send slides".into();
        items.push(second);
        speakers::name_voice(&s, m.id, "source:mic", "Me").unwrap();
        speakers::name_voice(&s, m.id, "source:system", "Ari").unwrap();
        if recover {
            s.save(&m).unwrap();
            ownership::recover_notes(&s).unwrap();
            m = s.get(m.id).unwrap();
        } else {
            notes::persist(&s, &mut m).unwrap();
        }
        notes::persist(&s, &mut m).unwrap();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(
                s.brain().get_entity(&row.promisor_id).unwrap().display_name,
                "Unassigned"
            );
        }
        assert_eq!(
            s.brain()
                .list_open_reviews(Some(ownership::KIND))
                .unwrap()
                .len(),
            2
        );
    }
}

#[tokio::test]
async fn cited_named_voice_requires_the_original_proposal_to_agree() {
    for (owner, ari, proposal, assigned, me_first) in [
        ("Dana Lee", "Ari Finch", Some("Dana Lee"), false, true),
        ("Dana Lee", "Ari Finch", Some("Dana"), false, true),
        ("Dana Lee", "Ari Finch", Some("Me"), false, true),
        ("Dana Lee", "Ari Finch", Some("I"), false, true),
        ("Dana Lee", "Ari Finch", Some("Ari Finch"), true, false),
        ("Dana Lee", "Ari Finch", Some("Casey Reed"), false, false),
        ("Dana Lee", "Ari Finch", Some("Speaker 1"), false, false),
        ("Dana Lee", "Ari Finch", Some("Unknown"), true, false),
        ("Dana Lee", "Ari Finch", None, false, false),
        ("박지현", "김유나", Some("본인"), false, true),
        ("박지현", "김유나", Some("나"), false, true),
        ("박지현", "김유나", Some("저"), false, true),
        ("박지현", "김유나", Some("화자 1"), false, false),
        ("박지현", "김유나", Some("미확인"), true, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        let labels = serde_json::from_value(json!([{"key":"voice","name":""}])).unwrap();
        let annotations = speakers::archive_annotations(&m, labels).unwrap();
        speakers::save(&s, m.id, &annotations).unwrap();
        let voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
        speakers::name_voice(&s, m.id, &voice, ari).unwrap();
        let item = &mut m.notes.as_mut().unwrap().promises[0];
        item.who = "Speaker 2".into();
        item.proposed_owner = proposal.map(str::to_owned);
        notes::persist(&s, &mut m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        assert_eq!(
            owed_by_name(&s, &m),
            if assigned { ari } else { "Unassigned" },
            "{proposal:?}"
        );
        let view = detail(State(s), Path(m.id), None).await.unwrap().0;
        if assigned {
            assert!(view["ownership"].as_array().unwrap().is_empty());
        } else {
            assert_eq!(view["ownership"][0]["meFirst"], me_first, "{proposal:?}");
        }
    }
}

#[tokio::test]
async fn answer_tracks_voice_clear_reopens_and_old_question_cannot_answer_again() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let labels = serde_json::from_value(json!([{"key":"voice","name":""}])).unwrap();
    let annotations = speakers::archive_annotations(&m, labels).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    let voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    let item = &mut m.notes.as_mut().unwrap().promises[0];
    item.who = "Speaker 1".into();
    item.proposed_owner = Some("Unknown".into());
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let ids = view["ownership"][0]["receiptIds"].clone();
    let answer = |name: &str| {
        Json(
            serde_json::from_value(json!({
                "receiptIds":ids,"answer":"named","personName":name
            }))
            .unwrap(),
        )
    };
    let _ = ownership::answer(State(s.clone()), Path(m.id), None, answer("Ari Finch"))
        .await
        .unwrap();
    m = s.get(m.id).unwrap();
    let receipt = owed_by(&s, &m).0;
    for (name, expected) in [("Dana Reed", "Dana Reed"), ("", "Unassigned")] {
        let before = serde_json::to_value(speakers::detail(&s, &m).unwrap()).unwrap();
        let edit = json!({"revision":before["revision"],"speakerId":voice,"name":name});
        let _ = speakers::rename(
            State(s.clone()),
            Path(m.id),
            Json(serde_json::from_value(edit).unwrap()),
        )
        .await
        .unwrap();
        m = s.get(m.id).unwrap();
        assert_eq!(owed_by(&s, &m).0, receipt);
        assert_eq!(owed_by_name(&s, &m), expected);
    }
    assert!(
        ownership::answer(State(s.clone()), Path(m.id), None, answer("Casey Reed"))
            .await
            .is_err()
    );
    let _ = ownership::answer(State(s.clone()), Path(m.id), None, answer("Ari Finch"))
        .await
        .unwrap();
    assert_eq!(owed_by_name(&s, &m), "Unassigned");
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    assert_ne!(view["ownership"][0]["receiptIds"], ids);
    assert_eq!(view["ownership"].as_array().unwrap().len(), 1);
}

fn owed_by_name(s: &MeetingsApp, m: &Meeting) -> String {
    s.brain().get_entity(&owed_by(s, m).1).unwrap().display_name
}

#[tokio::test]
async fn a_typed_answer_from_a_device_only_recording_stays_out_of_cloud_memory() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.device_only = true;
    m.phase = Phase::Complete;
    m.notes.as_mut().unwrap().promises[0].who = "Unknown".into();
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let name = "Nora Zircon";
    let request =
        json!({"receiptIds":view["ownership"][0]["receiptIds"],"answer":"named","personName":name});
    let _ = ownership::answer(
        State(s.clone()),
        Path(m.id),
        None,
        Json(serde_json::from_value(request).unwrap()),
    )
    .await
    .unwrap();
    assert_eq!(owed_by_name(&s, &m), name);
    let (projected, _) = super::super::cloud_memory::project(dir.path(), &s.chat.briefing).unwrap();
    assert!(
        projected
            .values()
            .all(|row| !row.to_string().contains(name))
    );
    m.device_only = false;
    s.save(&m).unwrap();
    let (projected, _) = super::super::cloud_memory::project(dir.path(), &s.chat.briefing).unwrap();
    assert!(projected.values().any(|row| row.to_string().contains(name)));
}

#[test]
fn saved_voice_keeps_its_original_page_through_join_regroup_and_namesake() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let mut second = m.segments[0].clone();
    second.start_ms += 5000;
    second.end_ms += 5000;
    m.segments.push(second);
    let set_layout = |left, right| {
        let labels = serde_json::from_value(json!([
            {"key":left,"name":""},{"key":right,"name":""}
        ]))
        .unwrap();
        speakers::save(
            &s,
            m.id,
            &speakers::archive_annotations(&m, labels).unwrap(),
        )
        .unwrap();
    };
    set_layout("left", "right");
    let turns = speakers::ownership_turns(&s, &m).unwrap();
    speakers::name_voice(&s, m.id, &turns[0].0, "Ari Finch").unwrap();
    let p = &mut m.notes.as_mut().unwrap().promises[0];
    p.who = "Speaker 1".into();
    p.proposed_owner = Some("Unknown".into());
    notes::persist(&s, &mut m).unwrap();
    let ari = owed_by(&s, &m).1;
    let brain = s.brain();
    let target = s
        .chat
        .memory
        .person(&[], "Casey Reed", None, None)
        .unwrap()
        .id;
    let event = notes::recording_event(&s, &m).unwrap().id;
    brain
        .merge_entities(&notes::commit("join-ari", "casey"), &ari, &target, &event)
        .unwrap();
    let join = brain.current_seq().unwrap();
    speakers::name_voice(&s, m.id, &turns[1].0, "Dana Lee").unwrap();
    notes::persist(&s, &mut m).unwrap();
    let labels = serde_json::from_value(json!([
        {"key":"new-left","name":""},{"key":"new-right","name":""}
    ]))
    .unwrap();
    speakers::save(
        &s,
        m.id,
        &speakers::archive_annotations(&m, labels).unwrap(),
    )
    .unwrap();
    notes::persist(&s, &mut m).unwrap();
    brain
        .undo_person_merge(&notes::commit("undo-join-ari", "casey"), &target, join)
        .unwrap();
    assert_eq!(owed_by(&s, &m).1, ari);
    let new_voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    speakers::name_voice(&s, m.id, &new_voice, "Ari Finch").unwrap();
    let namesake = s
        .chat
        .memory
        .person(&[], "Ari Finch", Some("other@example.test"), None)
        .unwrap()
        .id;
    assert_ne!(namesake, ari);
    let before = brain.current_seq().unwrap();
    notes::persist(&s, &mut m).unwrap();
    assert_eq!(brain.current_seq().unwrap(), before);
    assert_eq!(owed_by(&s, &m).1, ari);
    assert!(
        brain
            .list_open_reviews(Some(ownership::KIND))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn owner_given_voice_names_use_the_owner_page_unless_someone_else_shares_the_name() {
    for (owner, given, competing) in [
        ("Dana Lee", "Dana", None),
        ("박지현", "지현", None),
        ("Dana Lee", "Dana", Some("Dana Kim")),
        ("Dana Lee", "Dana", Some("Dana")),
        ("박지현", "지현", Some("김지현")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        if let Some(name) = competing {
            s.chat.memory.person(&[], name, None, None).unwrap();
        }
        let labels = serde_json::from_value(json!([{"key":"voice","name":""}])).unwrap();
        let annotations = speakers::archive_annotations(&m, labels).unwrap();
        speakers::save(&s, m.id, &annotations).unwrap();
        let voice = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
        speakers::name_voice(&s, m.id, &voice, given).unwrap();
        let item = &mut m.notes.as_mut().unwrap().promises[0];
        item.who = "Speaker 1".into();
        item.beneficiary = None;
        item.proposed_owner = Some(given.into());
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
        if competing.is_some() {
            assert_eq!(owed_by_name(&s, &m), "Unassigned");
            assert_eq!(view["ownership"][0]["meFirst"], true);
        } else {
            assert_eq!(owed_by(&s, &m).1, s.chat.memory.owner);
            assert!(view["ownership"].as_array().unwrap().is_empty());
            assert!(
                !s.brain()
                    .memory_index()
                    .unwrap()
                    .entries
                    .iter()
                    .any(|entry| {
                        entry.entity.id != s.chat.memory.owner && entry.entity.display_name == given
                    })
            );
        }
    }
}

#[tokio::test]
async fn explicit_me_rename_links_the_voice_to_the_account_without_guessing_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    write(
        &s.dir.join("preferences.json"),
        &json!({"ownerName":"Taesung"}),
    )
    .unwrap();
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let labels = serde_json::from_value(json!([{"key":"voice","name":""}])).unwrap();
    let annotations = speakers::archive_annotations(&m, labels).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    let speaker_id = speakers::ownership_turns(&s, &m).unwrap()[0].0.clone();
    speakers::name_voice(&s, m.id, &speaker_id, "태성").unwrap();
    let item = &mut m.notes.as_mut().unwrap().promises[0];
    item.who = "Speaker 1".into();
    item.proposed_owner = Some("Unknown".into());
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let before = serde_json::to_value(speakers::detail(&s, &m).unwrap()).unwrap();
    let rename = json!({"revision":before["revision"],"speakerId":speaker_id,"mine":true});
    let result = speakers::rename(
        State(s.clone()),
        Path(m.id),
        Json(serde_json::from_value(rename).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(
        serde_json::to_value(result).unwrap()["turns"][0]["name"],
        "Me"
    );
    assert_eq!(owed_by(&s, &m).1, s.chat.memory.owner);
}

fn transcript_roster(name: &str) -> Participant {
    serde_json::from_value(json!({"name":name,"source":"transcript"})).unwrap()
}

fn given_voice_meeting(s: &MeetingsApp, name: &str, channel: &str, second: &str) -> Meeting {
    let mut m = fixture(s);
    m.phase = Phase::Complete;
    m.segments[0].channel = Some(channel.into());
    m.segments.push(Segment {
        start_ms: 5000,
        end_ms: 6500,
        channel: Some(if channel == "system" { "mic" } else { "system" }.into()),
        text: "Let's discuss this next week.".into(),
    });
    let labels = serde_json::from_value(json!([
        {"key":"first","name":""},{"key":"second","name":""}
    ]))
    .unwrap();
    speakers::save(s, m.id, &speakers::archive_annotations(&m, labels).unwrap()).unwrap();
    let turns = speakers::ownership_turns(s, &m).unwrap();
    assert_ne!(turns[0].0, turns[1].0);
    speakers::name_voice(s, m.id, &turns[0].0, name).unwrap();
    speakers::name_voice(s, m.id, &turns[1].0, second).unwrap();
    let item = &mut m.notes.as_mut().unwrap().promises[0];
    item.who = "Speaker 1".into();
    item.proposed_owner = Some(name.into());
    item.beneficiary = None;
    m
}

fn legacy_roster_page(s: &MeetingsApp, m: &mut Meeting, name: &str) -> (String, String) {
    let mut participant = transcript_roster(name);
    let event = notes::recording_event(s, m).unwrap().id;
    let row = participants::row_id(m.id, &participant).to_string();
    let person = s
        .chat
        .memory
        .person(
            &[],
            name,
            None,
            Some(arca_brain::MeetingPerson {
                saved: None,
                row: &row,
                event: &event,
                at: m.created_at,
            }),
        )
        .unwrap()
        .id;
    notes::link(s, m.id, &event, &person).unwrap();
    participant.person_id = Some(person.clone());
    m.participants = Some(vec![participant]);
    s.save(m).unwrap();
    (person, event)
}

#[tokio::test]
async fn owner_transcript_rows_do_not_create_or_compete_as_person_pages() {
    for (owner, given, other) in [("Tessa Reed", "Tessa", "Robin"), ("한도윤", "도윤", "지현")]
    {
        for stale in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = app(dir.path());
            write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
            let mut first = given_voice_meeting(&s, given, "mic", other);
            let old = stale.then(|| legacy_roster_page(&s, &mut first, given).0);
            first.participants = Some(vec![transcript_roster(given)]);
            let second = given_voice_meeting(&s, given, "mic", other);
            for mut meeting in [first, second] {
                notes::persist(&s, &mut meeting).unwrap();
                s.save(&meeting).unwrap();
                assert!(meeting.participants.iter().flatten().next().is_none());
                assert_eq!(owed_by(&s, &meeting).1, s.chat.memory.owner);
                assert!(
                    s.brain()
                        .list_open_reviews(Some(ownership::KIND))
                        .unwrap()
                        .is_empty()
                );
            }
            let pages = s.brain().list_people().unwrap();
            let given_pages = pages
                .iter()
                .filter(|p| p.display_name == given)
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>();
            assert_eq!(given_pages, old.as_deref().into_iter().collect::<Vec<_>>());
        }
    }
}

#[tokio::test]
async fn corroborated_namesakes_and_system_only_given_voices_require_confirmation() {
    for (owner, given, namesake, other) in [
        ("Dana Lee", "Dana", "Dana Kim", "Robin"),
        ("한도윤", "도윤", "김도윤", "지현"),
    ] {
        for case in [
            "full name",
            "email",
            "calendar",
            "two voices",
            "system",
            "promise from",
            "promise to",
            "confirmed",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let s = app(dir.path());
            write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
            if case == "full name" {
                s.chat.memory.person(&[], namesake, None, None).unwrap();
            }
            for pass in 0..2 {
                let mut m = given_voice_meeting(
                    &s,
                    given,
                    if case == "system" { "system" } else { "mic" },
                    if case == "two voices" { given } else { other },
                );
                m.participants = Some(vec![transcript_roster(given)]);
                if pass == 0 {
                    match case {
                        "email" | "calendar" | "confirmed" => {
                            let mut row = json!({"name":given,"source":"transcript"});
                            match case {
                                "email" => row["email"] = json!("guest@example.test"),
                                "calendar" => row["source"] = json!("calendar"),
                                _ => row["confirmed"] = json!(true),
                            }
                            m.participants = Some(vec![serde_json::from_value(row).unwrap()]);
                        }
                        "promise from" | "promise to" => {
                            let (page, event) = legacy_roster_page(&s, &mut m, given);
                            let other = notes::participants_topic(s.brain(), m.id).unwrap();
                            let (from, to) = if case == "promise from" {
                                (page, other)
                            } else {
                                (other, page)
                            };
                            s.brain()
                                .add_promise(
                                    &notes::commit("previous-promise", given),
                                    arca_brain::NewPromise {
                                        commitment_key: format!("previous/{given}"),
                                        promisor_id: from,
                                        beneficiary_id: to,
                                        action: "Send the sketch".into(),
                                        source_event_id: event,
                                        source_span: arca_brain::SourceSpan::Record,
                                        due: None,
                                    },
                                    None,
                                )
                                .unwrap();
                        }
                        _ => {}
                    }
                }
                notes::persist(&s, &mut m).unwrap();
                s.save(&m).unwrap();
                let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
                assert_eq!(owed_by_name(&s, &m), "Unassigned", "{owner}/{case}/{pass}");
                assert_eq!(
                    view["ownership"][0]["meFirst"], true,
                    "{owner}/{case}/{pass}"
                );
            }
        }
    }
}

#[test]
fn shared_minjun_on_two_distinct_voices_stays_unassigned() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    write(
        &s.dir.join("preferences.json"),
        &json!({"ownerName":"정서윤"}),
    )
    .unwrap();
    for name in ["민준(김)", "민준(박)"] {
        let mut m = given_voice_meeting(&s, name, "mic", "정서윤");
        m.notes.as_mut().unwrap().promises[0].proposed_owner = Some("민준".into());
        notes::persist(&s, &mut m).unwrap();
        assert_eq!(owed_by_name(&s, &m), "Unassigned");
    }
}

#[test]
fn system_only_given_voice_keeps_the_guest_on_the_roster() {
    for (owner, given, other) in [("Dana Lee", "Dana", "Robin"), ("한도윤", "도윤", "지현")]
    {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
        let mut m = given_voice_meeting(&s, given, "system", other);
        m.participants = Some(vec![transcript_roster(given)]);
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let saved = s.get(m.id).unwrap();
        let participants = saved.participants.as_ref().unwrap();
        assert_eq!(participants.len(), 1);
        assert_eq!(participants[0].name, given);
        assert_ne!(
            participants[0].person_id.as_deref(),
            Some(s.chat.memory.owner.as_str())
        );
        assert_eq!(owed_by_name(&s, &saved), "Unassigned");
    }
}

#[tokio::test]
async fn voice_questions_group_by_proposal_and_only_matching_items_follow_a_rename() {
    for (owner, guest, self_label, first, second) in [
        ("Dana Lee", "Ari Finch", "Me", "Speaker 1", "Speaker 2"),
        ("박지현", "김유나", "나", "화자 1", "화자 2"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        let mut line = m.segments[0].clone();
        line.start_ms += 4000;
        line.end_ms += 4000;
        m.segments.push(line);
        let labels = serde_json::from_value(json!([
            {"key":"owner","name":""},{"key":"guest","name":""}
        ]))
        .unwrap();
        let archived = speakers::archive_annotations(&m, labels).unwrap();
        speakers::save(&s, m.id, &archived).unwrap();
        let mut annotations = json!(archived);
        for ((id, _), number) in speakers::ownership_turns(&s, &m)
            .unwrap()
            .into_iter()
            .zip([1, 2])
        {
            annotations["voices"][&id]["number"] = json!(number);
        }
        let annotations = serde_json::from_value(annotations).unwrap();
        speakers::save(&s, m.id, &annotations).unwrap();
        assert_eq!(speakers::ordinals(&s, &m), [Some(1), Some(2)]);
        let templates = &mut m.notes.as_mut().unwrap().promises;
        let template = templates.remove(0);
        for (i, proposal) in [owner, self_label, owner, self_label, second, first]
            .into_iter()
            .enumerate()
        {
            let mut item = template.clone();
            item.segment = 1;
            item.who = second.into();
            item.proposed_owner = Some(proposal.into());
            item.what = format!("Follow up on item {i}");
            templates.push(item);
        }
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
        let questions = view["ownership"].as_array().unwrap();
        assert_eq!(questions.len(), 3);
        assert_eq!(questions[0]["voice"], false);
        assert_eq!(questions[0]["meFirst"], true);
        assert_eq!(questions[0]["actions"].as_array().unwrap().len(), 4);
        assert_eq!(questions[1]["voice"], true);
        assert_eq!(questions[2]["voice"], false);
        assert_eq!(questions[2]["meFirst"], false);

        let request = json!({"receiptIds":questions[0]["receiptIds"],"answer":"mine"});
        let _ = ownership::answer(
            State(s.clone()),
            Path(m.id),
            None,
            Json(serde_json::from_value(request).unwrap()),
        )
        .await
        .unwrap();
        let mut m = s.get(m.id).unwrap();
        let turns = speakers::ownership_turns(&s, &m).unwrap();
        assert_eq!(turns[1].1, None);
        let notes = &m.notes.as_ref().unwrap().promises;
        assert!(
            notes[..4]
                .iter()
                .all(|p| p.voice_name.is_none() && p.voice_promisor.is_none())
        );
        let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
        assert_eq!(view["ownership"].as_array().unwrap().len(), 2);

        speakers::name_voice(&s, m.id, &turns[1].0, guest).unwrap();
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
        let promises = view["meeting"]["notes"]["promises"].as_array().unwrap();
        assert!(promises[..4].iter().all(|p| p["ownerConfirmed"] == true));
        assert_eq!(promises[4]["who"], guest);
        assert_eq!(promises[5]["unclearWhose"], true);
    }
}

#[tokio::test]
async fn explicitly_named_owner_voice_preserves_a_given_name_guest() {
    for (owner, given, me) in [("Dana Lee", "Dana", "Me"), ("박지현", "지현", "나")] {
        let dir = tempfile::tempdir().unwrap();
        let s = app(dir.path());
        write(&s.dir.join("preferences.json"), &json!({"ownerName":owner})).unwrap();
        let mut m = given_voice_meeting(&s, given, "mic", me);
        // Both voices came through a single microphone.
        m.segments[1].channel = Some("mic".into());
        let labels = serde_json::from_value(json!([
            {"key":"guest","name":""},{"key":"owner","name":""}
        ]))
        .unwrap();
        speakers::save(
            &s,
            m.id,
            &speakers::archive_annotations(&m, labels).unwrap(),
        )
        .unwrap();
        let turns = speakers::ownership_turns(&s, &m).unwrap();
        speakers::name_voice(&s, m.id, &turns[0].0, given).unwrap();
        speakers::name_voice(&s, m.id, &turns[1].0, me).unwrap();
        m.participants = Some(vec![transcript_roster(given)]);
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        assert_eq!(m.participants.as_ref().unwrap()[0].name, given);
        assert_eq!(owed_by_name(&s, &m), "Unassigned");
        let view = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
        assert_eq!(view["ownership"][0]["meFirst"], true);
    }
}

#[tokio::test]
async fn replay_finishes_a_committed_answer_with_a_pending_voice_name() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    owner(&s);
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let labels = serde_json::from_value(json!([{"key":"voice-1","name":""}])).unwrap();
    let annotations = speakers::archive_annotations(&m, labels).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    m.notes.as_mut().unwrap().promises[0].who = "Speaker 1".into();
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let detail = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let question = detail["ownership"][0]["receiptIds"][0].as_str().unwrap();
    let raw = json!({"receiptIds":[question],"answer":"mine"});
    let input: ownership::AnswerRequest = serde_json::from_value(raw).unwrap();
    let payload = serde_json::to_string(&input).unwrap();
    let ids = vec![
        m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap(),
    ];
    let command = notes::commit(&format!("{}/ownership/{question}", m.id), &payload);
    let turns = speakers::ownership_turns(&s, &m).unwrap();
    let pending = s.folder(m.id).join("pending-ownership-answer.json");
    super::write(
        &pending,
        &json!({
            "payload":payload,"ids":ids,"person":s.chat.memory.owner,
            "voice":turns[0].0,"previous_voice":turns[0].1,
        }),
    )
    .unwrap();
    s.brain()
        .answer_promise_reviews(&command, &ids, Some(&s.chat.memory.owner), None)
        .unwrap();

    let _ = ownership::answer(State(s.clone()), Path(m.id), None, Json(input))
        .await
        .unwrap();
    let m = s.get(m.id).unwrap();
    assert_eq!(
        speakers::ownership_turns(&s, &m).unwrap()[0].1.as_deref(),
        Some("Me")
    );
    assert_eq!(
        m.notes.unwrap().promises[0].voice_name.as_deref(),
        Some("Me")
    );
    assert!(!pending.exists());
}

#[tokio::test]
async fn retrying_a_rename_finishes_persisting_its_voice_effects() {
    let dir = tempfile::tempdir().unwrap();
    let s = app(dir.path());
    let mut m = fixture(&s);
    m.phase = Phase::Complete;
    let labels = serde_json::from_value(json!([{"key":"voice-1","name":""}])).unwrap();
    let annotations = speakers::archive_annotations(&m, labels).unwrap();
    speakers::save(&s, m.id, &annotations).unwrap();
    m.notes.as_mut().unwrap().promises[0].who = "Speaker 1".into();
    notes::persist(&s, &mut m).unwrap();
    s.save(&m).unwrap();
    let shown = detail(State(s.clone()), Path(m.id), None).await.unwrap().0;
    let revision = &shown["speakers"]["revision"];
    let speaker = &shown["speakers"]["turns"][0]["id"];
    let file = s.folder(m.id).join(speakers::FILE_NAME);
    let mut saved: Value = super::read(&file).unwrap();
    saved["pending_rename_from"] = revision.clone();
    saved["names"][speaker.as_str().unwrap()] = json!("Robin");
    super::write(&file, &saved).unwrap();

    let rename = json!({"revision":revision,"speakerId":speaker,"name":"Robin"});
    let _ = speakers::rename(
        State(s.clone()),
        Path(m.id),
        Json(serde_json::from_value(rename).unwrap()),
    )
    .await
    .unwrap();
    let saved: Value = super::read(&file).unwrap();
    assert!(saved.get("pending_rename_from").is_none());
    let m = s.get(m.id).unwrap();
    assert_eq!(
        speakers::ownership_turns(&s, &m).unwrap()[0].1.as_deref(),
        Some("Robin")
    );
}
